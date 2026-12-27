import AVFoundation
import Foundation
import ScribeCore
import ServiceManagement
import Sparkle

// UI calls run on the AppKit main thread. Capture writes on its own serial queue.
@MainActor private final class Platform {
  static let shared = Platform()
  var capture: Capture?
  var player: AVAudioPlayer?
  var state = "idle"
  var peak: Float = 0
  var seconds = 0.0
  var location: [String: Any] = [:]
  let locator = Locator()
  var updater: SPUStandardUpdaterController?
  var token = UUID()

  func start(input: Input, path: URL, locate: Bool) {
    guard capture == nil, state != "starting" else { return }
    state = "starting"
    seconds = 0
    peak = 0
    location = [:]
    token = UUID()
    let generation = token
    Task { [self] in
      if input.usesMic, !(await AVCaptureDevice.requestAccess(for: .audio)) {
        state = "denied"
        return
      }
      do {
        let device = try Capture(input, raw: path) { [self] duration, level, failure in
          DispatchQueue.main.async {
            guard self.token == generation else { return }
            self.seconds = duration
            self.peak = level
            if let failure { self.stop(failure == .storage ? "storage" : "lost") }
          }
        }
        capture = device
        try await device.start()
        guard state == "starting" else { return }
        state = "recording"
        if locate {
          locator.request { [self] fix, locality in
            guard self.token == generation else { return }
            self.location = [
              "lat": fix.coordinate.latitude, "lon": fix.coordinate.longitude,
              "accuracy": fix.horizontalAccuracy, "locality": locality ?? "",
            ]
          }
        }
      } catch {
        if capture == nil { state = "storage" } else { stop("lost") }
      }
    }
  }
  func stop(_ result: String) {
    guard let device = capture else { return }
    capture = nil
    state = "stopping"
    Task {
      do {
        try await device.stop()
        state = result
      } catch Problem.input { state = "lost" } catch { state = "storage" }
    }
  }
}

@_cdecl("vs_action")
@MainActor public func action(_ code: Int32, _ path: UnsafePointer<CChar>, _ value: Double) {
  let p = Platform.shared
  let url = URL(fileURLWithPath: String(cString: path))
  switch code {
  case 0...2:
    p.start(input: Input(rawValue: Int(code))!, path: url, locate: value != 0)
  case 3: p.stop("stopped")
  case 4: p.capture?.pause(value != 0)
  case 5:
    p.player?.stop()
    p.player = try? AVAudioPlayer(contentsOf: url)
    p.player?.currentTime = value
    if p.player?.play() != true && p.capture == nil { p.state = "playback" }
  case 6: p.player?.stop()
  case 7:
    Task {
      let allowed = await AVCaptureDevice.requestAccess(for: .audio)
      if p.capture == nil && p.state == "idle" { p.state = allowed ? "idle" : "denied" }
    }
  case 8:
    do {
      if value != 0 {
        try SMAppService.mainApp.register()
      } else {
        try SMAppService.mainApp.unregister()
      }
    } catch { p.state = "login" }
  case 9:
    if Bundle.main.object(forInfoDictionaryKey: "SUPublicEDKey") != nil {
      p.updater = SPUStandardUpdaterController(
        startingUpdater: true, updaterDelegate: nil, userDriverDelegate: nil)
    }
  case 10: p.updater?.checkForUpdates(nil)
  case 11: p.state = "idle"
  default: break
  }
}

@_cdecl("vs_status")
@MainActor public func status(_ buffer: UnsafeMutablePointer<UInt8>, _ capacity: Int) -> Int {
  let p = Platform.shared
  let fields: [String: Any] = [
    "state": p.state, "level": p.peak, "seconds": p.seconds,
    "playing": p.player?.isPlaying ?? false, "login": SMAppService.mainApp.status == .enabled,
    "updates": p.updater != nil, "location": p.location,
  ]
  guard let data = try? JSONSerialization.data(withJSONObject: fields), data.count <= capacity
  else { return 0 }
  data.copyBytes(to: buffer, count: data.count)
  return data.count
}

// Called only on a Rust worker. Never block the main or audio queue.
// All finite Unix timestamps are valid. NaN means no metadata and infinity means failure.
@_cdecl("vs_decode_timestamp")
public func decode(_ source: UnsafePointer<CChar>, _ target: UnsafePointer<CChar>) -> Double {
  let url = URL(fileURLWithPath: String(cString: source))
  let pcm = URL(fileURLWithPath: String(cString: target))
  let finished = DispatchSemaphore(value: 0)
  var result = Double.infinity
  Task.detached {
    defer { finished.signal() }
    do {
      try await Audio.decode(url, into: pcm)
      let metadata = try? await AVURLAsset(url: url).load(.creationDate)
      let date = try? await metadata?.load(.dateValue)
      result = date?.timeIntervalSince1970 ?? .nan
    } catch { result = .infinity }
  }
  finished.wait()
  return result
}
