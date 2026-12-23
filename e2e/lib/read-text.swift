// Prints the text in a picture, one line each.
import Foundation
import Vision

let request = VNRecognizeTextRequest()
request.recognitionLanguages = ["ja-JP", "en-US"]
request.usesLanguageCorrection = false
do {
    try VNImageRequestHandler(url: URL(fileURLWithPath: CommandLine.arguments[1])).perform([request])
} catch {
    // An uncaught error would leave a crash report behind.
    FileHandle.standardError.write(Data("\(error)\n".utf8))
    exit(1)
}
for line in request.results ?? [] {
    print(line.topCandidates(1).first?.string ?? "")
}
