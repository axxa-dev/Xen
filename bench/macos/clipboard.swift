// Copies and pastes files, text and pictures between the example `clipboard`, NSPasteboard and AppleScript (D-0063, D-0072);
// see docs/development.md.
// It replaces what is on the pasteboard of the person who is signed in, and never says what was there before.
//
//   swiftc -o clipboard-probe clipboard.swift && ./clipboard-probe path/to/clipboard
import AppKit

let peer = URL(fileURLWithPath: CommandLine.arguments[1])
let here = FileManager.default.temporaryDirectory.resolvingSymlinksInPath().appendingPathComponent(UUID().uuidString)
let from = here.appendingPathComponent("from"), into = here.appendingPathComponent("into")
let board = NSPasteboard.general

func end(_ wrong: String?) -> Never {
    try? FileManager.default.removeItem(at: here)
    print(wrong.map { "NOT AS EXPECTED: " + $0 } ?? "as expected")
    exit(wrong == nil ? 0 : 1)
}
func check(_ holds: Bool, _ what: String) { if !holds { end(what) } }

/// What a program says, and how long it took. This one answers meanwhile for what it has on the pasteboard, as programs
/// do, unless it is to be one that does not.
func run(_ program: URL, _ words: [String], deaf: Bool = false) -> (String, TimeInterval) {
    let task = Process(), out = Pipe(), begun = Date()
    (task.executableURL, task.arguments, task.standardOutput) = (program, words, out)
    do { try task.run() } catch { end("\(program.lastPathComponent) does not start") }
    while !deaf && task.isRunning { RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01)) }
    let said = out.fileHandleForReading.readDataToEndOfFile()
    task.waitUntilExit()
    return (String(decoding: said, as: UTF8.self).trimmingCharacters(in: .newlines), Date().timeIntervalSince(begun))
}
func says(_ wanted: [String], _ words: [String]) {
    let (said, _) = run(peer, words)
    check(said == wanted.joined(separator: "\n"), "it said '\(said)' to \(words[0])")
}
func script(_ line: String) -> String { run(URL(fileURLWithPath: "/usr/bin/osascript"), ["-e", line]).0 }

do {
    for folder in [from, into] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
    let files = ["one #1 100%.txt", "twø & 三.txt"].map(from.appendingPathComponent)
    for file in files { try "a file".write(to: file, atomically: false, encoding: .utf8) }
    let link = from.appendingPathComponent("a link")
    try FileManager.default.createSymbolicLink(at: link, withDestinationURL: URL(fileURLWithPath: "/usr/bin/true"))
    let all = files + [link], paths = all.map(\.path), listed = (["copy"] + paths).joined(separator: "\t")

    // Into itself, twice, and there for the next one after it ended.
    says(["can cut false"], ["can cut"])
    says(["written true", listed, listed], ["copy"] + paths + ["--", "files", "--", "files"])
    says(["any true", listed], ["any", "--", "files"])
    // A cut is not taken, and what was there stays.
    says(["written false", listed], ["cut", paths[0], "--", "files"])
    let found = board.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
    check(found?.map(\.path) == paths, "NSPasteboard has other files")
    check(script("POSIX path of (the clipboard as «class furl»)") == paths[0], "AppleScript has another file")
    says(["copied 3"], ["paste", into.path])
    print("copy, itself, one another, NSPasteboard and AppleScript")

    board.clearContents()
    check(board.writeObjects(all.reversed() as [NSURL]), "NSPasteboard takes nothing")
    says([(["copy"] + paths.reversed()).joined(separator: "\t")], ["files"])
    let (none, took) = run(peer, ["files"], deaf: true)
    // It is one that was asked just now, and has what it gave then.
    check(none == "no files" || none.hasPrefix("copy"), "it said '\(none)'")
    print(String(format: "NSPasteboard to it: in their order; again while that sleeps: %@ after %.2f s", none.prefix(8).description, took))
    board.clearContents()
    check(board.writeObjects([link as NSURL]), "NSPasteboard takes nothing")
    let (deaf, waited) = run(peer, ["files"], deaf: true)
    check(deaf == "no files" && waited < 2, "it said '\(deaf)' after \(waited) s")
    print(String(format: "files of a program that does not answer: given up after %.2f s, with its start", waited))
    board.clearContents()
    board.setString("words", forType: .string)
    says(["no files", "text words"], ["files", "--", "text"])
    _ = script("set the clipboard to (POSIX file \"\(link.path)\")")
    says([(["copy", link.path]).joined(separator: "\t")], ["files"])
    says(["written true", "any false", "no files", "text words"],
         ["write", "words", "--", "any", "--", "files", "--", "text"])
    print("AppleScript to it, and text in the place of files")
    board.clearContents()
    board.setString("wörds 🎉\nand more", forType: .string)
    says(["text wörds 🎉\tand more"], ["text"])
    says(["written true", "text wörds 🎉"], ["write", "wörds 🎉", "--", "text"])
    check(board.string(forType: .string) == "wörds 🎉", "NSPasteboard has another text")
    says(["written true", "length 9000000"], ["repeat", "A line of a text. ", "500000", "--", "length"])
    check(board.string(forType: .string)?.utf8.count == 9_000_000, "of a long text a part is missing")
    print("text: itself and both ways, and 9 MB of it")

    let image = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 3, pixelsHigh: 2, bitsPerSample: 8, samplesPerPixel: 4,
                                 hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    for (x, y) in [(0, 0), (1, 0), (2, 0), (0, 1), (1, 1), (2, 1)] {
        image.setColor(NSColor(deviceRed: CGFloat(x) / 4, green: CGFloat(y) / 2, blue: 1, alpha: 1), atX: x, y: y)
    }
    let given = here.appendingPathComponent("given.png"), had = here.appendingPathComponent("had.png")
    let png = image.representation(using: .png, properties: [:])!
    try png.write(to: given)
    // Older programs give this alone.
    board.clearContents()
    board.setData(image.tiffRepresentation, forType: .tiff)
    says(["pictured true", "any false", "no text"], ["pictured", "--", "any", "--", "text"])
    let (saved, _) = run(peer, ["save", had.path])
    check(saved.hasPrefix("saved"), "it said '\(saved)' to a TIFF")
    let made = NSBitmapImageRep(data: try Data(contentsOf: had))
    check(made?.pixelsWide == 3 && made?.pixelsHigh == 2, "a TIFF becomes another picture")
    if let now = made?.colorAt(x: 2, y: 1), let was = image.colorAt(x: 2, y: 1) {
        let apart = max(abs(now.redComponent - was.redComponent), abs(now.greenComponent - was.greenComponent))
        check(apart < 0.03, "a TIFF has other colours, \(apart) apart")
    } else { end("a TIFF has no colours") }
    says(["written true", "saved \(png.count)"], ["picture", given.path, "--", "save", had.path])
    check(board.data(forType: .png) == png && NSImage(pasteboard: board) != nil, "NSPasteboard has another picture")
    print("pictures: a TIFF to it, and the file both ways")
    end(nil)
} catch { end("\(error)") }
