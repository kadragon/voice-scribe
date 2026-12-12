@preconcurrency import AVFoundation
import ScreenCaptureKit
import ScribeCore

final class Capture: NSObject, SCStreamOutput, SCStreamDelegate, @unchecked Sendable {
  private let mic = Microphone()
  private let queue = DispatchQueue(label: "audio.writer", qos: .userInitiated)
  private let input: Input
  private let writer: CaptureWriter
  private var stream: SCStream?
  private var watchdog: DispatchSourceTimer?

  init(_ input: Input, raw: URL, update: @escaping (Double, Float, Problem?) -> Void) throws {
    self.input = input
    writer = try CaptureWriter(input, raw: raw, update: update)
    super.init()
  }

  @MainActor
  func start() async throws {
    if input.usesSystem {
      let content = try await SCShareableContent.excludingDesktopWindows(
        false, onScreenWindowsOnly: true)
      guard let display = content.displays.first, queue.sync(execute: { !writer.closed }) else {
        throw Problem.input
      }
      let config = SCStreamConfiguration()
      config.capturesAudio = true
      config.excludesCurrentProcessAudio = true
      config.sampleRate = 48000
      config.channelCount = 1
      config.width = 2
      config.height = 2
      config.minimumFrameInterval = CMTime(value: 1, timescale: 1)
      let filter = SCContentFilter(display: display, excludingWindows: [])
      let stream = SCStream(filter: filter, configuration: config, delegate: self)
      self.stream = stream
      try stream.addStreamOutput(self, type: .audio, sampleHandlerQueue: queue)
      try await stream.startCapture()
    }
    guard queue.sync(execute: { !writer.closed }) else { return }
    if input.usesMic {
      try mic.start { [weak self] buffer, time in
        guard let self else { return }
        guard time.isHostTimeValid, buffer.frameLength > 0,
          let copy = AVAudioPCMBuffer(pcmFormat: buffer.format, frameCapacity: buffer.frameLength)
        else {
          self.fail()
          return
        }
        copy.frameLength = buffer.frameLength
        let source = UnsafeMutableAudioBufferListPointer(buffer.mutableAudioBufferList)
        let target = UnsafeMutableAudioBufferListPointer(copy.mutableAudioBufferList)
        for (src, dst) in zip(source, target) {
          guard let from = src.mData, let to = dst.mData, src.mDataByteSize >= dst.mDataByteSize
          else {
            self.fail()
            return
          }
          to.copyMemory(from: from, byteCount: Int(dst.mDataByteSize))
        }
        self.queue.async { [weak self] in
          self?.writer.receive(
            copy, time: AVAudioTime.seconds(forHostTime: time.hostTime),
            mic: true, sample: time.isSampleTimeValid ? time.sampleTime : nil)
        }
      }
      mic.observeConfiguration { [weak self] in self?.fail() }
    }
    queue.sync {
      writer.resetClock()
      let timer = DispatchSource.makeTimerSource(queue: queue)
      timer.schedule(deadline: .now() + 2, repeating: 1)
      timer.setEventHandler { [weak self] in
        self?.writer.checkInputs(now: ProcessInfo.processInfo.systemUptime)
      }
      timer.resume()
      watchdog = timer
    }
  }

  private func fail() {
    queue.async { [weak self] in self?.writer.fail(.input) }
  }

  func stream(_ stream: SCStream, didStopWithError error: Error) { fail() }

  func stream(
    _ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType
  ) {
    guard type == .audio else { return }
    guard sample.isValid, sample.dataReadiness == .ready,
      let description = sample.formatDescription,
      let count = Int32(exactly: sample.numSamples), count > 0,
      let buffer = AVAudioPCMBuffer(
        pcmFormat: AVAudioFormat(cmAudioFormatDescription: description),
        frameCapacity: UInt32(count))
    else {
      writer.fail(.input)
      return
    }
    buffer.frameLength = buffer.frameCapacity
    guard
      CMSampleBufferCopyPCMDataIntoAudioBufferList(
        sample, at: 0, frameCount: count,
        into: buffer.mutableAudioBufferList) == noErr
    else {
      writer.fail(.input)
      return
    }
    writer.receive(buffer, time: sample.presentationTimeStamp.seconds, mic: false)
  }

  func pause(_ value: Bool) {
    queue.sync { writer.pause(value, at: AVAudioTime.seconds(forHostTime: mach_absolute_time())) }
  }

  @MainActor
  func stop() async throws {
    queue.sync { watchdog?.cancel() }
    if input.usesMic { mic.stop() }
    if let stream {
      do { try await stream.stopCapture() } catch { queue.sync { writer.fail(.input) } }
      try? stream.removeStreamOutput(self, type: .audio)
      self.stream = nil
    }
    try queue.sync { try writer.close() }
  }
}

// Accessed only on audio.writer. The same path accepts timestamped synthetic buffers in tests.
final class CaptureWriter {
  private let input: Input
  private let handle: FileHandle
  private let update: (Double, Float, Problem?) -> Void
  private var mixer: Mixer
  private var converters = [Bool: AudioStreamConverter]()
  private var frames = 0
  private var paused = false
  private var resumedAt = 0.0
  private var lastMic = 0.0, lastSystem = 0.0
  private var failure: Problem?
  private(set) var closed = false

  init(_ input: Input, raw: URL, update: @escaping (Double, Float, Problem?) -> Void) throws {
    self.input = input
    self.update = update
    mixer = Mixer(input)
    try Data().write(to: raw, options: .withoutOverwriting)
    handle = try FileHandle(forWritingTo: raw)
  }

  private var duration: Double { Double(frames) / Double(Audio.rate) }

  func resetClock() {
    lastMic = ProcessInfo.processInfo.systemUptime
    lastSystem = lastMic
  }

  func checkInputs(now: Double) {
    guard !closed, !paused else { return }
    if (input.usesMic && now - lastMic > 2) || (input.usesSystem && now - lastSystem > 2) {
      fail(.input)
    }
  }

  func fail(_ problem: Problem) {
    guard !closed, failure == nil || (failure != .storage && problem == .storage) else { return }
    failure = problem
    update(duration, 0, problem)
  }

  func receive(
    _ buffer: AVAudioPCMBuffer, time: Double, mic: Bool,
    sample: AVAudioFramePosition? = nil
  ) {
    guard !closed, !paused, failure == nil else { return }
    if resumedAt > 0 && time + Double(buffer.frameLength) / buffer.format.sampleRate <= resumedAt {
      return
    }
    let now = ProcessInfo.processInfo.systemUptime
    if mic { lastMic = now } else { lastSystem = now }
    do {
      let converter = try converters[mic] ?? AudioStreamConverter(buffer.format)
      converters[mic] = converter
      let (samples, stamp) = try converter.convert(buffer, at: time, sample: sample)
      try append(samples, at: stamp, mic: mic)
    } catch { fail(.input) }
  }

  private func append(_ samples: [Float], at stamp: Double, mic: Bool) throws {
    // A callback can straddle resume. Keep the playable part, including delayed converter output.
    if stamp < resumedAt {
      let skip = min(Double(samples.count), ((resumedAt - stamp) * Double(Audio.rate)).rounded())
      if skip == Double(samples.count) { return }
      write(try mixer.append(Array(samples.dropFirst(Int(skip))), at: resumedAt, mic: mic))
    } else {
      write(try mixer.append(samples, at: stamp, mic: mic))
    }
  }

  private func write(_ mixed: [Float]) {
    guard !mixed.isEmpty, failure != .storage else { return }
    let pcm = mixed.map { Int16(max(-1, min(1, $0)) * 32767) }
    do {
      try pcm.withUnsafeBytes { try handle.write(contentsOf: $0) }
      frames += pcm.count
      if frames % (2 * Audio.rate) < pcm.count { try handle.synchronize() }
      if failure == nil { update(duration, mixed.map(abs).max() ?? 0, nil) }
    } catch { fail(.storage) }
  }

  private func drain() {
    if input == .both && converters.count == 1 { fail(.input) }
    for (mic, converter) in converters {
      do {
        let (samples, stamp) = try converter.finish()
        try append(samples, at: stamp, mic: mic)
      } catch { fail(.input) }
    }
    if mixer.disjoint { fail(.input) }
    write(mixer.drain())
    converters.removeAll()
    mixer = Mixer(input)
  }

  func pause(_ value: Bool, at time: Double) {
    guard !closed, failure == nil, paused != value else { return }
    paused = value
    if paused {
      drain()
      do { try handle.synchronize() } catch { fail(.storage) }
      if failure == nil { update(duration, 0, nil) }
    } else {
      resumedAt = time
      resetClock()
    }
  }

  func close() throws {
    guard !closed else { return }
    drain()
    if frames == 0 { fail(.input) }
    do { try handle.synchronize() } catch { fail(.storage) }
    do { try handle.close() } catch { fail(.storage) }
    closed = true
    if let failure {
      update(duration, 0, failure)
      throw failure
    }
    update(duration, 0, nil)
  }
}
