// Sets a build's What to Test in TestFlight to the notes on stdin, once App Store Connect lists it.
//
//   APPLE_API_KEY=… APPLE_API_KEY_ID=… APPLE_API_ISSUER_ID=… \
//       swift scripts/testflight-notes.swift <bundle id> <version> <build> < notes.txt
import CryptoKit
import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
}

let environment = ProcessInfo.processInfo.environment
let arguments = CommandLine.arguments
guard arguments.count == 4,
      let pem = environment["APPLE_API_KEY"],
      let keyID = environment["APPLE_API_KEY_ID"],
      let issuer = environment["APPLE_API_ISSUER_ID"]
else {
    print("usage: APPLE_API_KEY=… APPLE_API_KEY_ID=… APPLE_API_ISSUER_ID=… swift testflight-notes.swift <bundle id> <version> <build>")
    exit(2)
}
let (bundleID, version, build) = (arguments[1], arguments[2], arguments[3])
let key = try! P256.Signing.PrivateKey(pemRepresentation: pem)

let notesLimit = 4000
let notes = fitted(String(decoding: FileHandle.standardInput.readDataToEndOfFile(), as: UTF8.self))
guard !notes.isEmpty else {
    print("No changes to note")
    exit(0)
}

/// The notes' whole lines that fit in What to Test's 4000 characters.
func fitted(_ text: String) -> String {
    var kept = ""
    for line in text.split(separator: "\n") {
        let next = kept.isEmpty ? String(line) : kept + "\n" + line
        guard next.count <= notesLimit else { break }
        kept = next
    }
    return kept
}

func base64URL(_ data: Data) -> String {
    data.base64EncodedString()
        .replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_")
        .replacingOccurrences(of: "=", with: "")
}

func json(_ object: Any) -> Data {
    try! JSONSerialization.data(withJSONObject: object)
}

func token() throws -> String {
    let now = Int(Date().timeIntervalSince1970)
    let header = json(["alg": "ES256", "kid": keyID, "typ": "JWT"])
    let claims = json(["iss": issuer, "iat": now, "exp": now + 600, "aud": "appstoreconnect-v1"] as [String: Any])
    let signed = base64URL(header) + "." + base64URL(claims)
    let signature = try key.signature(for: Data(signed.utf8)).rawRepresentation
    return signed + "." + base64URL(signature)
}

func call(_ method: String, _ path: String, _ body: [String: Any]? = nil) async throws -> [String: Any] {
    var request = URLRequest(url: URL(string: "https://api.appstoreconnect.apple.com" + path)!)
    request.httpMethod = method
    request.setValue("Bearer \(try token())", forHTTPHeaderField: "Authorization")
    if let body {
        request.httpBody = json(body)
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
    }
    let (data, response) = try await URLSession.shared.data(for: request)
    let status = (response as? HTTPURLResponse)?.statusCode ?? 0
    guard (200..<300).contains(status) else {
        throw Failure(description: "\(method) \(path) answered \(status): \(String(decoding: data, as: UTF8.self))")
    }
    guard !data.isEmpty else { return [:] }
    return (try JSONSerialization.jsonObject(with: data) as? [String: Any]) ?? [:]
}

func items(_ response: [String: Any]) -> [[String: Any]] {
    response["data"] as? [[String: Any]] ?? []
}

func setNotes() async throws {
    guard let appID = items(try await call("GET", "/v1/apps?filter%5BbundleId%5D=\(bundleID)")).first?["id"] as? String else {
        throw Failure(description: "No app has the bundle identifier \(bundleID)")
    }

    // The build shows up in App Store Connect a few minutes after its upload.
    var buildID: String?
    for _ in 0..<40 {
        let builds = try await call(
            "GET",
            "/v1/builds?filter%5Bapp%5D=\(appID)&filter%5Bversion%5D=\(build)&filter%5BpreReleaseVersion.version%5D=\(version)"
        )
        buildID = items(builds).first?["id"] as? String
        if buildID != nil { break }
        try await Task.sleep(for: .seconds(30))
    }
    guard let buildID else {
        throw Failure(description: "App Store Connect didn't list build \(version) (\(build)) within 20 minutes")
    }

    let localizations = items(try await call("GET", "/v1/builds/\(buildID)/betaBuildLocalizations"))
    if localizations.isEmpty {
        _ = try await call("POST", "/v1/betaBuildLocalizations", [
            "data": [
                "type": "betaBuildLocalizations",
                "attributes": ["locale": "en-US", "whatsNew": notes],
                "relationships": ["build": ["data": ["type": "builds", "id": buildID]]],
            ],
        ])
    }
    for localization in localizations {
        guard let id = localization["id"] as? String else { continue }
        _ = try await call("PATCH", "/v1/betaBuildLocalizations/\(id)", [
            "data": ["type": "betaBuildLocalizations", "id": id, "attributes": ["whatsNew": notes]],
        ])
    }
    print("✓ Set What to Test for \(version) (\(build)):\n\(notes)")
}

do {
    try await setNotes()
} catch {
    print(error)
    exit(1)
}
