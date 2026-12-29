// vncove-apple-translate
// Batch text translation via Apple's Translation framework (macOS 15+).
// Uses a hidden window and class-based view model so translationTask fires
// without any visible UI.
//
// Input JSON (stdin or --file path):
//   { "source": "ja", "target": "en", "texts": ["…"], "checkpoint": "/optional/path" }
// Output JSON (stdout):
//   { "translations": ["…"], "source": "ja", "target": "en", "error": null }
// Progress (stderr):
//   PROGRESS <done> <total>
//   SAMPLE <src>\t<tgt>       (every 10 lines)

import AppKit
import Foundation
import SwiftUI
import Translation

// MARK: - I/O Types

struct Request: Codable {
    var source: String
    var target: String
    var texts: [String]
    var checkpoint: String?
}

struct Response: Codable {
    var translations: [String]
    var source: String
    var target: String
    var error: String?
}

// MARK: - Checkpoint support

struct CheckpointPayload: Codable {
    var index: Int
    var results: [String]
}

// MARK: - Placeholder masking

/// Replaces Ren'Py tags ({b}, {/b}, {cps=20}, …), Ren'Py interpolations ([var]),
/// and Japanese corner brackets with stable placeholder tokens ⟪N⟫.
/// Returns the masked string and the ordered list of original fragments.
func maskPlaceholders(_ text: String) -> (masked: String, fragments: [String]) {
    // Patterns to mask (in application order)
    let patterns: [String] = [
        #"\{[^}]*\}"#,   // Ren'Py text tags  {b} {/b} {color=#fff} …
        #"\[[^\]]*\]"#,  // Ren'Py interpolations [player_name] [count!i]
    ]

    var fragments: [String] = []
    var result = text

    // Japanese corner brackets — map to ASCII surrogates before regex masking
    result = result.replacingOccurrences(of: "「", with: "<<")
    result = result.replacingOccurrences(of: "」", with: ">>")

    // Regex-based masking: for each pattern, scan forward and replace matches
    for pattern in patterns {
        guard let regex = try? NSRegularExpression(pattern: pattern) else { continue }
        var out = ""
        var lastEnd = result.startIndex
        let nsStr = result as NSString
        let fwdMatches = regex.matches(in: result, range: NSRange(location: 0, length: nsStr.length))
        for match in fwdMatches {
            let range = Range(match.range, in: result)!
            let fragment = String(result[range])
            let idx = fragments.count
            fragments.append(fragment)
            out += result[lastEnd..<range.lowerBound]
            out += "⟪\(idx)⟫"
            lastEnd = range.upperBound
        }
        out += result[lastEnd...]
        result = out
    }

    return (masked: result, fragments: fragments)
}

/// Restores placeholder tokens back to original fragments.
/// If a token is missing from the translated string, appends the fragment at the end.
func unmask(_ translated: String, fragments: [String]) -> String {
    var result = translated
    var missing: [String] = []
    for (idx, frag) in fragments.enumerated() {
        let token = "⟪\(idx)⟫"
        if result.contains(token) {
            result = result.replacingOccurrences(of: token, with: frag)
        } else {
            missing.append(frag)
        }
    }
    // Also restore Japanese brackets from their ASCII surrogates
    result = result.replacingOccurrences(of: "<<", with: "「")
    result = result.replacingOccurrences(of: ">>", with: "」")
    if !missing.isEmpty {
        result += missing.joined()
    }
    return result
}

// MARK: - CLI Parsing

enum HelperError: LocalizedError {
    case badInput(String)
    case unavailable(String)

    var errorDescription: String? {
        switch self {
        case .badInput(let s), .unavailable(let s): return s
        }
    }
}

func readRequest() throws -> Request {
    let args = CommandLine.arguments.dropFirst()  // drop argv[0]
    // --file <path>
    if let fileIdx = args.firstIndex(of: "--file"), args.index(after: fileIdx) < args.endIndex {
        let path = args[args.index(after: fileIdx)]
        let data = try Data(contentsOf: URL(fileURLWithPath: path))
        var req = try JSONDecoder().decode(Request.self, from: data)
        // --checkpoint <path> may override JSON field
        if let cpIdx = args.firstIndex(of: "--checkpoint"), args.index(after: cpIdx) < args.endIndex {
            req.checkpoint = args[args.index(after: cpIdx)]
        }
        return req
    }
    // stdin
    let data = FileHandle.standardInput.readDataToEndOfFile()
    guard !data.isEmpty else {
        throw HelperError.badInput("Empty stdin: expected JSON payload.")
    }
    var req = try JSONDecoder().decode(Request.self, from: data)
    if let cpIdx = args.firstIndex(of: "--checkpoint"), args.index(after: cpIdx) < args.endIndex {
        req.checkpoint = args[args.index(after: cpIdx)]
    }
    return req
}

// MARK: - Output helpers

func writeResponse(_ res: Response) {
    let enc = JSONEncoder()
    if let data = try? enc.encode(res), let s = String(data: data, encoding: .utf8) {
        fputs(s + "\n", stdout)
        fflush(stdout)
    }
}

func finish(_ res: Response, code: Int32 = 0) -> Never {
    writeResponse(res)
    fflush(stdout)
    fflush(stderr)
    exit(code)
}

// MARK: - Checkpoint writer

func writeCheckpoint(path: String, index: Int, results: [String]) {
    let payload = CheckpointPayload(index: index, results: results)
    if let data = try? JSONEncoder().encode(payload) {
        try? data.write(to: URL(fileURLWithPath: path))
    }
}

// MARK: - View Model (class-based, @MainActor-safe)

@available(macOS 15.0, *)
@MainActor
final class TranslateViewModel: ObservableObject {
    @Published var configuration: TranslationSession.Configuration?
    @Published var started = false
    @Published var taskBegan = false

    let request: Request

    init(request: Request) {
        self.request = request
    }
}

// MARK: - SwiftUI View

@available(macOS 15.0, *)
struct TranslateHostView: View {
    @ObservedObject var vm: TranslateViewModel

    var body: some View {
        Color.clear
            .frame(width: 1, height: 1)
            .translationTask(vm.configuration) { session in
                vm.taskBegan = true
                await run(session: session)
            }
            .task {
                guard !vm.started else { return }
                vm.started = true
                await prepareAndStart()
            }
    }

    @MainActor
    private func prepareAndStart() async {
        let source = Locale.Language(identifier: vm.request.source)
        let target = Locale.Language(identifier: vm.request.target)

        fputs("STATUS Checking language packs…\n", stderr); fflush(stderr)

        let availability = LanguageAvailability()
        let status = await availability.status(from: source, to: target)
        fputs("STATUS LanguageAvailability: \(String(describing: status))\n", stderr); fflush(stderr)

        switch status {
        case .installed:
            break
        case .supported:
            finish(
                Response(
                    translations: [],
                    source: vm.request.source,
                    target: vm.request.target,
                    error: "Apple language pack for \(vm.request.source) → \(vm.request.target) isn’t installed. In System Settings, open General → Language & Region → Translation Languages and download both languages, then try again."
                ),
                code: 5
            )
        case .unsupported:
            finish(
                Response(
                    translations: [],
                    source: vm.request.source,
                    target: vm.request.target,
                    error: "Apple Translate does not support \(vm.request.source) → \(vm.request.target)."
                ),
                code: 6
            )
        @unknown default:
            break
        }

        fputs("STATUS Starting session…\n", stderr); fflush(stderr)
        vm.configuration = TranslationSession.Configuration(source: source, target: target)

        // Fail-fast: if translationTask never fires the session within 20 s, give up.
        try? await Task.sleep(nanoseconds: 20_000_000_000)
        if !vm.taskBegan {
            finish(
                Response(
                    translations: [],
                    source: vm.request.source,
                    target: vm.request.target,
                    error: "Apple Translate couldn’t start. In System Settings, open General → Language & Region → Translation Languages and download both languages, then try again."
                ),
                code: 7
            )
        }
    }

    @MainActor
    private func run(session: TranslationSession) async {
        let request = vm.request
        let total = max(request.texts.count, 1)
        var out = [String](repeating: "", count: request.texts.count)

        // Mask placeholders
        var fragmentsMap: [[String]] = []
        var batchRequests: [TranslationSession.Request] = []
        var emptyIndices: Set<Int> = []

        for (idx, text) in request.texts.enumerated() {
            if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                out[idx] = text
                emptyIndices.insert(idx)
                fragmentsMap.append([])
            } else {
                let (masked, frags) = maskPlaceholders(text)
                fragmentsMap.append(frags)
                batchRequests.append(
                    TranslationSession.Request(
                        sourceText: masked,
                        clientIdentifier: "\(idx)"
                    )
                )
            }
        }

        do {
            var done = emptyIndices.count
            // Emit initial progress for empty lines
            for _ in emptyIndices {
                fputs("PROGRESS \(done) \(total)\n", stderr)
            }

            // Batch translate all non-empty texts at once (returns [TranslationSession.Response])
            let responses = try await session.translations(from: batchRequests)
            for response in responses {
                guard let idStr = response.clientIdentifier, let idx = Int(idStr) else { continue }
                let restored = unmask(response.targetText, fragments: fragmentsMap[idx])
                out[idx] = restored
                done += 1

                fputs("PROGRESS \(done) \(total)\n", stderr)

                // Sample every 10 lines
                if done == 1 || done == total || done % 10 == 0 {
                    let srcOne = request.texts[idx]
                        .replacingOccurrences(of: "\n", with: " ")
                        .replacingOccurrences(of: "\t", with: " ")
                    let tgtOne = restored
                        .replacingOccurrences(of: "\n", with: " ")
                        .replacingOccurrences(of: "\t", with: " ")
                    if !tgtOne.isEmpty {
                        fputs("SAMPLE \(srcOne)\t\(tgtOne)\n", stderr)
                    }
                }
                fflush(stderr)

                // Checkpoint every 100 items
                if let cpPath = request.checkpoint, done % 100 == 0 {
                    writeCheckpoint(path: cpPath, index: done, results: Array(out.prefix(done)))
                }
            }

            fflush(stderr)

            // Final checkpoint
            if let cpPath = request.checkpoint {
                writeCheckpoint(path: cpPath, index: done, results: out)
            }

            fputs("STATUS Finished\n", stderr); fflush(stderr)
            finish(
                Response(
                    translations: out,
                    source: request.source,
                    target: request.target,
                    error: nil
                ),
                code: 0
            )
        } catch {
            finish(
                Response(
                    translations: [],
                    source: request.source,
                    target: request.target,
                    error: error.localizedDescription
                ),
                code: 2
            )
        }
    }
}

// MARK: - App Delegate

final class AppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?
    private let request: Request

    init(request: Request) {
        self.request = request
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if #available(macOS 15.0, *) {
            let vm = TranslateViewModel(request: request)
            let host = NSHostingView(rootView: TranslateHostView(vm: vm))
            host.frame = NSRect(x: 0, y: 0, width: 1, height: 1)

            // Hidden window — just a carrier for the SwiftUI view hierarchy so
            // translationTask can fire. Never ordered front.
            let w = NSWindow(
                contentRect: NSRect(x: 0, y: 0, width: 1, height: 1),
                styleMask: [.borderless],
                backing: .buffered,
                defer: false
            )
            w.isReleasedWhenClosed = false
            w.contentView = host
            // Do NOT call w.orderFrontRegardless() — window stays hidden.
            self.window = w

            // Absolute timeout: 45 minutes for very large batches
            DispatchQueue.main.asyncAfter(deadline: .now() + 60 * 45) {
                finish(
                    Response(
                        translations: [],
                        source: self.request.source,
                        target: self.request.target,
                        error: "Apple Translate timed out after 45 minutes."
                    ),
                    code: 4
                )
            }
        } else {
            finish(
                Response(
                    translations: [],
                    source: request.source,
                    target: request.target,
                    error: "Apple Translate requires macOS 15 Sequoia or later."
                ),
                code: 3
            )
        }
    }
}

// MARK: - Entry Point

let request: Request
do {
    request = try readRequest()
} catch {
    writeResponse(Response(translations: [], source: "", target: "", error: error.localizedDescription))
    exit(1)
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let delegate = AppDelegate(request: request)
app.delegate = delegate
app.run()
