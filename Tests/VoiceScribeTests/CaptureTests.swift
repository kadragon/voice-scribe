import AVFoundation
import ScribeCore
import XCTest

@testable import VoiceScribe

final class CaptureTests: XCTestCase {
  private func signal(_ frames: Int, rate: Double = 48000, level: Float = 0.5) -> AVAudioPCMBuffer {
    let format = AVAudioFormat(standardFormatWithSampleRate: rate, channels: 1)!
    let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: UInt32(frames))!
    buffer.frameLength = UInt32(frames)
    buffer.floatChannelData![0].initialize(repeating: level, count: frames)
    return buffer
  }

  private func journal(_ ext: String = "pcm") -> URL {
    let url = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
      .appendingPathExtension(ext)
    addTeardownBlock { try? FileManager.default.removeItem(at: url) }
    return url
  }

  // Run with TEST_RUNNER_VOICE_SCRIBE_LONG_CAPTURE=1 xcodebuild test -scheme VoiceScribe -destination 'platform=macOS'
  func testOneHourMixedCaptureWithPause() throws {
    try XCTSkipUnless(
      ProcessInfo.processInfo.environment["VOICE_SCRIBE_LONG_CAPTURE"] == "1",
      "Opt in to the one-hour synthetic recording (115.2 MB of temporary PCM).")
    let url = journal()
    var seconds = 0.0
    let writer = try CaptureWriter(.both, raw: url) { duration, _, problem in
      XCTAssertNil(problem)
      seconds = duration
    }
    let reader = try FileHandle(forReadingFrom: url)
    defer { try? reader.close() }
    let frames = 1600
    let mic = signal(frames, rate: 16000)
    let system = signal(frames, rate: 16000)
    let paused = signal(frames, rate: 16000, level: 1)
    // Give each 100 ms block a distinct mixed level. Neither source alone matches it.
    func level(_ block: Int) -> Float {
      Float(block < 18_000 ? block - 18_001 : block - 17_998) / 32768
    }
    for block in 0..<36_000 {
      if block == 18_000 {
        writer.pause(true, at: 1801)
        XCTAssertEqual(seconds, 1800)
        XCTAssertEqual(try reader.seekToEnd(), 57_600_000)
        for i in 0..<100 {
          let stamp = 1801 + Double(i) / 10
          writer.receive(paused, time: stamp, mic: true)
          writer.receive(paused, time: stamp, mic: false)
        }
        writer.pause(false, at: 1811)
        XCTAssertEqual(seconds, 1800)
      }
      autoreleasepool {
        let stamp = 1 + Double(block) / 10 + (block >= 18_000 ? 10 : 0)
        let offset: Float = (block / 300).isMultiple(of: 2) ? 0.25 : -0.25
        mic.floatChannelData![0].update(repeating: level(block) + offset, count: frames)
        system.floatChannelData![0].update(repeating: level(block) - offset, count: frames)
        writer.receive(mic, time: stamp, mic: true)
        writer.receive(system, time: stamp, mic: false)
      }
    }
    XCTAssertEqual(try reader.seekToEnd(), 115_200_000)
    try writer.close()
    XCTAssertEqual(seconds, 3600)
    let data = try Data(contentsOf: url, options: .mappedIfSafe)
    guard data.count == 115_200_000 else { return XCTFail("Unexpected PCM size: \(data.count)") }
    data.withUnsafeBytes { bytes in
      let pcm = bytes.bindMemory(to: Int16.self)
      for block in 0..<36_000 {
        let expected = Int16(level(block) * 32767)
        let start = block * frames
        if !pcm[start..<(start + frames)].allSatisfy({ $0 == expected }) {
          return XCTFail("Unexpected mixed samples at block \(block)")
        }
      }
    }
  }

  func testPauseDrainsConverterAndRejectsDelayedInput() throws {
    let url = journal()
    var seconds = 0.0
    let writer = try CaptureWriter(.microphone, raw: url) { duration, _, problem in
      seconds = duration
      XCTAssertNil(problem)
    }
    writer.receive(signal(4800), time: 10, mic: true, sample: 0)
    writer.pause(true, at: 10.1)
    XCTAssertEqual(try Data(contentsOf: url).count, 3200)
    writer.receive(signal(4800), time: 20, mic: true)
    writer.checkInputs(now: ProcessInfo.processInfo.systemUptime + 5)
    writer.pause(false, at: 100)
    writer.receive(signal(4800), time: 99.9, mic: true)
    writer.receive(signal(4800), time: 100, mic: true, sample: 500000)
    writer.pause(false, at: 100.03)
    writer.receive(signal(4800), time: 100.1, mic: true, sample: 504800)
    try writer.close()
    try writer.close()
    XCTAssertEqual(seconds, 0.3, accuracy: 1e-6)
    XCTAssertEqual(try Data(contentsOf: url).count, 9600)
  }

  func testMixedRatesAndSkewPreserveFirstAndLastSpeech() throws {
    let url = journal()
    let writer = try CaptureWriter(.both, raw: url) { _, _, error in XCTAssertNil(error) }
    for i in 0..<100 {
      let start = 12 + Double(i) * 0.01
      writer.receive(signal(441, rate: 44100), time: start, mic: true)
      writer.receive(signal(480, level: -0.5), time: start + 0.02, mic: false)
    }
    try writer.close()
    let data = try Data(contentsOf: url)
    XCTAssertEqual(data.count, 2 * 16320)
    data.withUnsafeBytes { bytes in
      let pcm = bytes.bindMemory(to: Int16.self)
      guard pcm.count > 16000 else { return XCTFail("Truncated capture") }
      XCTAssertGreaterThan(pcm[160], 15000)
      XCTAssertLessThan(abs(pcm[8000]), 50)
      XCTAssertLessThan(pcm[pcm.count - 160], -15000)
    }
  }

  func testMissingSourcePreservesAvailableAudio() throws {
    let url = journal()
    var failure: Problem?
    let writer = try CaptureWriter(.both, raw: url) { _, _, error in failure = error }
    writer.resetClock()
    writer.receive(signal(4800), time: 2, mic: false)
    writer.checkInputs(now: ProcessInfo.processInfo.systemUptime + 3)
    XCTAssertEqual(failure, .input)
    XCTAssertThrowsError(try writer.close()) { XCTAssertEqual($0 as? Problem, .input) }
    XCTAssertEqual(try Data(contentsOf: url).count, 3200)
  }

  func testDroppedSamplesAndInvalidTimestampsStopCapture() throws {
    for (time, sample) in [(2.1, 4900), (2.2, 4800), (Double.nan, 4800)] {
      let url = journal()
      var failure: Problem?
      let writer = try CaptureWriter(.microphone, raw: url) { _, _, error in failure = error }
      writer.receive(signal(4800), time: 2, mic: true, sample: 0)
      writer.receive(signal(4800), time: time, mic: true, sample: Int64(sample))
      XCTAssertEqual(failure, .input)
      XCTAssertThrowsError(try writer.close()) { XCTAssertEqual($0 as? Problem, .input) }
      XCTAssertEqual(try Data(contentsOf: url).count, 3200)
    }
  }

  func testResumeInsideBufferPreservesPartialSpeech() throws {
    let url = journal()
    let writer = try CaptureWriter(.system, raw: url) { _, _, error in XCTAssertNil(error) }
    writer.pause(true, at: 1)
    writer.pause(false, at: 2.05)
    writer.receive(signal(1600, rate: 16000), time: 2, mic: false)
    writer.receive(signal(1600, rate: 16000), time: 2.1, mic: false)
    try writer.close()
    XCTAssertEqual(try Data(contentsOf: url).count, 4800)
  }

  func testDisjointClocksFailWithAudioSavedInOrder() throws {
    let url = journal()
    let writer = try CaptureWriter(.both, raw: url) { _, _, _ in }
    writer.receive(signal(4800), time: 3, mic: true)
    writer.receive(signal(4800, level: -0.5), time: 1, mic: false)
    XCTAssertThrowsError(try writer.close()) { XCTAssertEqual($0 as? Problem, .input) }
    let data = try Data(contentsOf: url)
    XCTAssertEqual(data.count, 6400)
    data.withUnsafeBytes { bytes in
      let pcm = bytes.bindMemory(to: Int16.self)
      guard pcm.count == 3200 else { return XCTFail("Truncated capture") }
      XCTAssertLessThan(pcm[800], -15000)
      XCTAssertGreaterThan(pcm[2400], 15000)
    }
  }

  func testEmptyCaptureFailsAndJournalIsNeverReplaced() throws {
    let url = journal()
    let writer = try CaptureWriter(.microphone, raw: url) { _, _, _ in }
    XCTAssertThrowsError(try writer.close()) { XCTAssertEqual($0 as? Problem, .input) }
    let original = Data([1, 2])
    try original.write(to: url)
    XCTAssertThrowsError(try CaptureWriter(.system, raw: url) { _, _, _ in })
    XCTAssertEqual(try Data(contentsOf: url), original)
  }

  func testImportFinalizesPCMAndPreservesOriginal() async throws {
    let source = journal("wav")
    let destination = journal()
    let buffer = signal(1600, rate: 16000)
    do {
      let file = try AVAudioFile(forWriting: source, settings: buffer.format.settings)
      try file.write(from: buffer)
    }
    let original = try Data(contentsOf: source)
    try await Audio.decode(source, into: destination)
    let pcm = try Data(contentsOf: destination)
    XCTAssertEqual(pcm.count, 3200)
    do {
      try await Audio.decode(source, into: destination)
      XCTFail("Existing output was replaced")
    } catch {
      XCTAssertEqual(try Data(contentsOf: destination), pcm)
    }
    XCTAssertEqual(try Data(contentsOf: source), original)
  }

  func testClockDriftDoesNotAccumulate() throws {
    var mixer = Mixer(.both)
    var count = 0
    for i in 0..<100 {
      let frame = i * 160
      count += try mixer.append(
        [Float](repeating: 0.5, count: 160),
        at: Double(frame) / 16000, mic: true
      ).count
      count += try mixer.append(
        [Float](repeating: -0.5, count: 160),
        at: Double(frame + i / 5) / 16000, mic: false
      ).count
    }
    XCTAssertEqual(count, 16000)
    XCTAssertEqual(mixer.drain().count, 19)
  }
}
