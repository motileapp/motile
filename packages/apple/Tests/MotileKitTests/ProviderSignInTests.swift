import XCTest

@testable import MotileKit

/// Signing an OpenCode account in to a provider.
final class ProviderSignInTests: XCTestCase {
    private let key: JSON = ["id": "key", "name": "API key", "fields": [["key": "key", "name": "API key", "secret": true, "required": true]]]
    private let page: JSON = ["id": "page", "name": "ChatGPT", "opens_page": true]

    private func provider(_ name: String, _ methods: [JSON], signedIn: Bool = false) -> SignInProvider {
        SignInProvider(json: ["id": name.lowercased(), "name": name, "signed_in": signedIn, "methods": methods])
    }

    private func form(_ fields: [JSON]) -> ProviderForm {
        let provider = provider("Azure", [["id": "key", "name": "API key", "fields": fields]])
        return ProviderForm(provider: provider, method: provider.methods[0])
    }

    func testTheFieldsOfAFormFollowTheOnesTheyDependOn() {
        var form = form([
            [
                "key": "place", "name": "Place", "value": "cloud", "required": true,
                "options": [["value": "cloud", "name": "Cloud"], ["value": "own", "name": "My own"]],
            ],
            ["key": "url", "name": "Address", "required": true, "only_when": ["key": "place", "value": "own"]],
            ["key": "note", "name": "Note"],
        ])
        let values = { (form: ProviderForm) in form.json["values"] as? [String: String] }
        XCTAssertEqual(form.fields.map(\.key), ["place", "note"])
        XCTAssertTrue(form.ready)
        XCTAssertEqual(values(form), ["place": "cloud", "note": ""])

        form.values["place"] = "own"
        XCTAssertEqual(form.fields.map(\.key), ["place", "url", "note"])
        XCTAssertFalse(form.ready)
        form.values["url"] = "  "
        XCTAssertFalse(form.ready)
        form.values["url"] = " https://models.example.com\n"
        XCTAssertTrue(form.ready)
        XCTAssertEqual(values(form), ["place": "own", "url": "https://models.example.com", "note": ""])

        form.values["place"] = "cloud"
        XCTAssertEqual(values(form), ["place": "cloud", "note": ""])
        XCTAssertEqual(form.json.string("id"), "azure")
        XCTAssertEqual(form.json.string("method"), "key")
    }

    func testPickingAProviderGoesOnToWhatItAsksFor() {
        let steps = { (methods: [JSON], method: Int?) -> [AccountProviders.Step] in
            let providers = AccountProviders(signIn: AccountSignIn())
            let picked = self.provider("OpenAI", methods)
            providers.add()
            providers.pick(picked)
            if let method { providers.pick(picked.methods[method], of: picked) }
            return providers.path
        }
        XCTAssertEqual(steps([key], nil), [.providers, .fields])
        XCTAssertEqual(steps([page], nil), [.providers, .page])
        let several = provider("OpenAI", [page, key])
        XCTAssertEqual(steps([page, key], nil), [.providers, .methods(several)])
        XCTAssertEqual(steps([page, key], 0), [.providers, .methods(several), .page])
        XCTAssertEqual(steps([page, key], 1), [.providers, .methods(several), .fields])
    }

    func testWhatASignInsPageEndsWith() {
        let end = { AccountSignIn.PageEnd(link: $0) }
        XCTAssertEqual(end([:]), .showsCode)
        XCTAssertEqual(end(["ends_with": "code"]), .showsCode)
        XCTAssertEqual(end(["ends_with": "address"]), .address)
        XCTAssertEqual(end(["ends_with": "nothing"]), .nothing)
        XCTAssertEqual(end(["code": "ABCD-1234"]), .enters("ABCD-1234"))
        XCTAssertEqual([.showsCode, .address, .nothing, .enters("A")].map(\AccountSignIn.PageEnd.finishesItself), [false, false, true, true])
        XCTAssertEqual([.showsCode, .address, .nothing, .enters("A")].map(\AccountSignIn.PageEnd.showsCodeFirst), [false, false, false, true])
    }
}
