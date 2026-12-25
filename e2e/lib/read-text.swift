// Prints the text in a picture, one line each. Before the text stand its left, top, width and height, as shares of
// the picture and with tabs in between.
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
    // Vision counts from the bottom.
    let box = line.boundingBox
    let place = [box.minX, 1 - box.maxY, box.width, box.height].map { "\($0)" }
    print((place + [line.topCandidates(1).first?.string ?? ""]).joined(separator: "\t"))
}
