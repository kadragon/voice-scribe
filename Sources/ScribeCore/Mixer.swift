import Foundation

package struct Mixer {
  private struct Track {
    var samples = [Float]()
    var start: Int?
    var end: Int? { start.map { $0 + samples.count } }

    mutating func append(_ values: [Float], at frame: Int) throws {
      // Correct small clock drift without accumulating skew across long recordings.
      // A timestamp jump of more than 2 ms indicates lost or reordered input.
      let delta = frame - (end ?? frame)
      guard abs(delta) <= Audio.rate / 500 else { throw Problem.input }
      if start == nil { start = frame }
      if delta > 0 { samples += repeatElement(0, count: delta) }
      samples += values.dropFirst(max(0, -delta))
    }

    mutating func consume(_ count: Int) {
      samples.removeFirst(count)
      start? += count
    }
  }

  private let input: Input
  private var microphone = Track(), system = Track()
  package init(_ input: Input) { self.input = input }

  // Both clocks use host time. Keep only the unpaired tail until the other source catches up.
  package mutating func append(_ values: [Float], at time: Double, mic: Bool) throws -> [Float] {
    guard let frame = Int(exactly: (time * Double(Audio.rate)).rounded()),
      frame >= 0, frame < Int.max / 2, values.allSatisfy(\.isFinite)
    else { throw Problem.input }
    if values.isEmpty { return [] }
    if mic {
      try microphone.append(values, at: frame)
    } else {
      try system.append(values, at: frame)
    }
    if input != .both { return drain() }
    guard max(microphone.samples.count, system.samples.count) <= Audio.rate * 2 else {
      throw Problem.input
    }
    guard let a = microphone.start, let b = system.start,
      let endA = microphone.end, let endB = system.end
    else { return [] }
    let offset = max(a, b)
    let end = min(endA, endB)
    guard end > offset else { return [] }
    // Preserve one-sided speech during startup, ignoring a single frame of rounding noise.
    var result = [Float]()
    if abs(a - b) > 1 {
      result += (a < b ? microphone : system).samples.prefix(abs(a - b))
    }
    for frame in offset..<end {
      result.append((microphone.samples[frame - a] + system.samples[frame - b]) * 0.5)
    }
    microphone.consume(end - a)
    system.consume(end - b)
    return result
  }

  package var disjoint: Bool { !microphone.samples.isEmpty && !system.samples.isEmpty }

  package mutating func drain() -> [Float] {
    let result =
      (microphone.start ?? 0) <= (system.start ?? 0)
      ? microphone.samples + system.samples : system.samples + microphone.samples
    microphone.consume(microphone.samples.count)
    system.consume(system.samples.count)
    return result
  }
}

package enum Problem: Error { case input, storage, missing }
package enum Input: Int {
  case microphone, system, both
  package var usesMic: Bool { self != .system }
  package var usesSystem: Bool { self != .microphone }
}
