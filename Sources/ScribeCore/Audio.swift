import AVFoundation

package enum Audio {
  package static let rate = 16000
  // AVAssetReader decodes imports without touching their containers.
  package static func decode(_ url: URL, into destination: URL, range: CMTimeRange? = nil)
    async throws
  {
    let asset = AVURLAsset(url: url)
    guard let track = try await asset.loadTracks(withMediaType: .audio).first else {
      throw Problem.missing
    }
    let reader = try AVAssetReader(asset: asset)
    if let range { reader.timeRange = range }
    let output = AVAssetReaderTrackOutput(
      track: track,
      outputSettings: [
        AVFormatIDKey: kAudioFormatLinearPCM, AVSampleRateKey: rate, AVNumberOfChannelsKey: 1,
        AVLinearPCMBitDepthKey: 16, AVLinearPCMIsFloatKey: false, AVLinearPCMIsBigEndianKey: false,
      ])
    guard reader.canAdd(output) else { throw Problem.missing }
    reader.add(output)
    guard reader.startReading() else { throw Problem.missing }
    try Data().write(to: destination, options: .withoutOverwriting)
    let handle = try FileHandle(forWritingTo: destination)
    while let sample = output.copyNextSampleBuffer() {
      guard let block = sample.dataBuffer, block.dataLength > 0 else { throw Problem.missing }
      var bytes = Data(count: block.dataLength)
      let status = bytes.withUnsafeMutableBytes {
        CMBlockBufferCopyDataBytes(
          block, atOffset: 0, dataLength: block.dataLength, destination: $0.baseAddress!)
      }
      guard status == noErr else { throw Problem.missing }
      try handle.write(contentsOf: bytes)
    }
    guard reader.status == .completed, try handle.offset() > 0 else { throw Problem.missing }
    try handle.synchronize()
    try handle.close()
  }
}

// Timestamp converted frames by media time, including the samples still inside the resampler.
package final class AudioStreamConverter {
  private let converter: AVAudioConverter
  private var expectedFrames = 0.0
  private var emitted = 0
  private var lastEnd = 0.0
  private var expectedSample: AVAudioFramePosition?

  package init(_ format: AVAudioFormat) throws {
    guard format.sampleRate > 0, format.channelCount > 0,
      let output = AVAudioFormat(standardFormatWithSampleRate: Double(Audio.rate), channels: 1),
      let converter = AVAudioConverter(from: format, to: output)
    else { throw Problem.input }
    self.converter = converter
  }

  package func convert(_ buffer: AVAudioPCMBuffer, at time: Double, sample: AVAudioFramePosition?)
    throws -> ([Float], Double)
  {
    guard buffer.frameLength > 0, time.isFinite, time >= 0, buffer.format == converter.inputFormat,
      expectedFrames == 0 || abs(time - lastEnd) <= 0.002,
      expectedSample == nil || sample == expectedSample
    else { throw Problem.input }
    expectedSample = sample.map { $0 + AVAudioFramePosition(buffer.frameLength) }
    let timestamp = time - (expectedFrames - Double(emitted)) / Double(Audio.rate)
    let duration = Double(buffer.frameLength) / buffer.format.sampleRate
    lastEnd = time + duration
    expectedFrames += duration * Double(Audio.rate)
    return (try read(buffer), timestamp)
  }

  package func finish() throws -> ([Float], Double) {
    let timestamp = lastEnd - (expectedFrames - Double(emitted)) / Double(Audio.rate)
    let tail = try read(nil)
    guard abs(expectedFrames - Double(emitted)) <= 1 else { throw Problem.input }
    return (tail, timestamp)
  }

  private func read(_ input: AVAudioPCMBuffer?) throws -> [Float] {
    let remaining = Int(expectedFrames.rounded()) - emitted
    guard remaining >= 0,
      let out = AVAudioPCMBuffer(
        pcmFormat: converter.outputFormat, frameCapacity: AVAudioFrameCount(remaining + 128))
    else { throw Problem.input }
    var supplied = false
    let status = converter.convert(to: out, error: nil) { _, state in
      guard let input else {
        state.pointee = .endOfStream
        return nil
      }
      if supplied {
        state.pointee = .noDataNow
        return nil
      }
      supplied = true
      state.pointee = .haveData
      return input
    }
    guard status != .error, let samples = out.floatChannelData else { throw Problem.input }
    let count = min(remaining, Int(out.frameLength))
    emitted += count
    return Array(UnsafeBufferPointer(start: samples[0], count: count))
  }
}
