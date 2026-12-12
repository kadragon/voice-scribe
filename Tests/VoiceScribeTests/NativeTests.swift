import ScribeCore
import VoiceScribe
import XCTest

final class NativeTests: XCTestCase {
  func testDeniedMicrophoneCannotStart() {
    let microphone = Microphone(permission: { .denied })
    XCTAssertThrowsError(try microphone.start { _, _ in XCTFail("Unexpected audio") }) { error in
      XCTAssertEqual((error as NSError).code, CocoaError.fileReadNoPermission.rawValue)
    }
  }
  func testMixedHostTimeAndPause() throws {
    var mixer = Mixer(.both)
    XCTAssertEqual(try mixer.append([1, 1, 1], at: 0, mic: true), [])
    XCTAssertEqual(try mixer.append([0.5, -1], at: 1.0 / 16000, mic: false), [0.75, 0])
    mixer = Mixer(.both)
    XCTAssertEqual(try mixer.append([1], at: 120, mic: true), [])
    XCTAssertEqual(try mixer.append([-1], at: 120, mic: false), [0])
    var system = Mixer(.system)
    XCTAssertEqual(try system.append([0.25], at: 0, mic: false), [0.25])
    var mic = Mixer(.microphone)
    XCTAssertEqual(try mic.append([0.75], at: 0, mic: true), [0.75])
  }
}
