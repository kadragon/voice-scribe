import AVFoundation

public final class Microphone {
  private let engine = AVAudioEngine()
  private var tapped = false
  private var observer: NSObjectProtocol?

  private let permission: () -> AVAuthorizationStatus
  public init(
    permission: @escaping () -> AVAuthorizationStatus = {
      AVCaptureDevice.authorizationStatus(for: .audio)
    }
  ) {
    self.permission = permission
  }

  public func start(_ receive: @escaping (AVAudioPCMBuffer, AVAudioTime) -> Void) throws {
    guard permission() == .authorized else {
      throw CocoaError(.fileReadNoPermission)
    }
    let node = engine.inputNode
    let format = node.outputFormat(forBus: 0)
    guard format.sampleRate > 0, format.channelCount > 0 else {
      throw CocoaError(.fileReadUnknown)
    }
    node.installTap(onBus: 0, bufferSize: 1024, format: format, block: receive)
    tapped = true
    do { try engine.start() } catch {
      stop()
      throw error
    }
  }

  package func observeConfiguration(_ changed: @escaping () -> Void) {
    observer = NotificationCenter.default.addObserver(
      forName: .AVAudioEngineConfigurationChange, object: engine, queue: nil
    ) { _ in changed() }
  }

  public func stop() {
    if let observer {
      NotificationCenter.default.removeObserver(observer)
      self.observer = nil
    }
    engine.stop()
    if tapped {
      engine.inputNode.removeTap(onBus: 0)
      tapped = false
    }
  }
}
