// Prints the text in a picture, one line each. Part of test.sh.
import Foundation
import Vision

let request = VNRecognizeTextRequest()
request.usesLanguageCorrection = false
let picture = URL(fileURLWithPath: CommandLine.arguments[1])
try VNImageRequestHandler(url: picture).perform([request])
for line in request.results ?? [] {
    print(line.topCandidates(1).first?.string ?? "")
}
