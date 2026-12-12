import CoreLocation

final class Locator: NSObject, CLLocationManagerDelegate {
  private let manager = CLLocationManager()
  private var result: ((CLLocation, String?) -> Void)?
  func request(_ callback: @escaping (CLLocation, String?) -> Void) {
    result = callback
    manager.delegate = self
    manager.desiredAccuracy = kCLLocationAccuracyHundredMeters
    if manager.authorizationStatus == .notDetermined {
      manager.requestWhenInUseAuthorization()
    } else {
      locate()
    }
  }
  private func locate() {
    if manager.authorizationStatus == .authorizedAlways { manager.requestLocation() }
  }
  func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
    if result != nil { locate() }
  }
  func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
    guard let location = locations.last, let callback = result else { return }
    result = nil
    CLGeocoder().reverseGeocodeLocation(location) { places, _ in
      callback(location, places?.first?.locality)
    }
  }
  func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) { result = nil }
}
