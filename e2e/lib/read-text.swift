// Prints the text in a piece of a picture, one line each: read-text PICTURE LEFT TOP WIDTH HEIGHT LARGER
// The place is in shares of the picture, and the piece is looked at so many times larger. Vision overlooks small words,
// above all in a large picture with much in it. Before each line stand its left, top, width and height, as shares of
// the piece and with tabs in between. Lines that stand on their head are left out.
import Foundation
import ImageIO
import Vision

func fail(_ why: String) -> Never {
    FileHandle.standardError.write(Data("\(why)\n".utf8))
    exit(1)
}

let arguments = CommandLine.arguments
guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: arguments[1]) as CFURL, nil),
    var picture = CGImageSourceCreateImageAtIndex(source, 0, nil)
else { fail("no picture: \(arguments[1])") }
let numbers = arguments.dropFirst(2).compactMap(Double.init)
guard numbers.count == 5 else { fail("a place and how much larger") }
let (width, height) = (Double(picture.width), Double(picture.height))
let place = CGRect(
    x: numbers[0] * width, y: numbers[1] * height, width: numbers[2] * width, height: numbers[3] * height)
guard let piece = picture.cropping(to: place) else { fail("outside the picture: \(place)") }
picture = piece
if numbers[4] != 1 {
    let size = CGSize(width: Double(piece.width) * numbers[4], height: Double(piece.height) * numbers[4])
    guard
        let larger = CGContext(
            data: nil, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
    else { fail("too large: \(size)") }
    larger.interpolationQuality = .high
    larger.draw(piece, in: CGRect(origin: .zero, size: size))
    picture = larger.makeImage()!
}

let request = VNRecognizeTextRequest()
request.recognitionLanguages = ["ja-JP", "en-US"]
request.usesLanguageCorrection = false
do {
    try VNImageRequestHandler(cgImage: picture).perform([request])
} catch {
    // An uncaught error would leave a crash report behind.
    fail("\(error)")
}
for line in request.results ?? [] {
    // Now and then Vision thinks that an upright line stands on its head, and reads it that way round: 机上（あなた）
    // became （344）丁14. Our pictures have no such lines, so this one counts as overlooked.
    if line.topRight.x < line.topLeft.x { continue }
    // Vision counts from the bottom.
    let box = line.boundingBox
    let place = [box.minX, 1 - box.maxY, box.width, box.height].map { "\($0)" }
    print((place + [line.topCandidates(1).first?.string ?? ""]).joined(separator: "\t"))
}
