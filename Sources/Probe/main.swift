import AVFoundation

#if SWIFT_PACKAGE
  import ScribeCore
#endif

@main struct Probe {
  static func main() async throws {
    guard await AVCaptureDevice.requestAccess(for: .audio) else {
      print("Microphone denied. No capture.")
      return
    }
    try measure()
  }

  static func measure() throws {
    let mic = Microphone()
    var passed = 0
    for trial in 0...20 {
      let first = DispatchSemaphore(value: 0)
      let start = ProcessInfo.processInfo.systemUptime
      try mic.start { buffer, _ in
        if buffer.frameLength > 0 { first.signal() }
      }
      let received = first.wait(timeout: .now() + 2) == .success
      let latency = ProcessInfo.processInfo.systemUptime - start
      mic.stop()
      print(trial, received, latency)
      if trial > 0 && received && latency <= 1 { passed += 1 }
    }
    print("Warm starts within 1 second: \(passed)/20")
    if passed < 19 { exit(1) }
  }
}
