// Decode every QR PNG given as an argument with CoreImage; prints "<path>\t<text or NONE>".
import CoreImage
import Foundation
let det = CIDetector(ofType: CIDetectorTypeQRCode, context: nil, options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])!
for path in CommandLine.arguments.dropFirst() {
  guard let img = CIImage(contentsOf: URL(fileURLWithPath: path)) else { print("\(path)\tNONE"); continue }
  let f = det.features(in: img) as! [CIQRCodeFeature]
  print("\(path)\t\(f.first?.messageString ?? "NONE")")
}
