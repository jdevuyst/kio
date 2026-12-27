import FfiSwiftExactHostBindings

private func requireExactHostContract<H: FfiSwiftExactHostBindingsHost>(
    _: H.Type,
    flag: H.MainProvider.Flag,
    unused: H.UnusedProvider.Unused,
    token: H.MainProvider.Token
) {
    let left: H.LeftProvider.Shared = 0
    let right: H.RightProvider.Shared = 0
    let text: H.MainProvider.Text = ""
    let signed: H.MainProvider.WideSigned = 0
    let unsigned: H.MainProvider.WideUnsigned = 0
    let float: H.MainProvider.FloatBox = 0.0
    let falseFlag: H.MainProvider.Flag = false
    let falseUnused: H.UnusedProvider.Unused = false

    precondition(flag == falseFlag)
    precondition(unused == falseUnused)
    _ = (left, right, text, signed, unsigned, float, token)
}

struct LeftShared: ExpressibleByIntegerLiteral, Equatable {
    typealias IntegerLiteralType = Int64
    let raw: Int64

    init(integerLiteral value: Int64) {
        raw = value
    }
}

struct RightShared: ExpressibleByIntegerLiteral, Equatable {
    typealias IntegerLiteralType = Int128
    let raw: Int128

    init(integerLiteral value: Int128) {
        raw = value
    }
}

struct TextValue: ExpressibleByStringLiteral, Equatable {
    typealias StringLiteralType = StaticString
    let raw: String

    init(stringLiteral value: StaticString) {
        raw = value.description
    }

    init(raw: String) {
        self.raw = raw
    }
}

struct TokenValue: Equatable {
    let raw: UInt8
}

struct FlagValue: ExpressibleByBooleanLiteral, Equatable {
    typealias BooleanLiteralType = Bool
    let raw: Bool
    let tag: UInt8

    init(booleanLiteral value: Bool) {
        raw = value
        tag = 0
    }

    init(raw: Bool, tag: UInt8) {
        self.raw = raw
        self.tag = tag
    }

    static func == (left: FlagValue, right: FlagValue) -> Bool {
        left.raw == right.raw
    }
}

struct WideSignedValue: ExpressibleByIntegerLiteral, Equatable {
    typealias IntegerLiteralType = Int128
    let raw: Int128

    init(integerLiteral value: Int128) {
        raw = value
    }
}

struct WideUnsignedValue: ExpressibleByIntegerLiteral, Equatable {
    typealias IntegerLiteralType = UInt128
    let raw: UInt128

    init(integerLiteral value: UInt128) {
        raw = value
    }
}

struct FloatBoxValue: ExpressibleByFloatLiteral {
    typealias FloatLiteralType = Double
    let raw: Double

    init(floatLiteral value: Double) {
        raw = value
    }
}

struct SwiftLeftProvider: FfiSwiftExactHostBindingsCapabilities.Left.Host {
    typealias Root = ExactHost
    typealias Shared = LeftShared
}
struct SwiftRightProvider: FfiSwiftExactHostBindingsCapabilities.Right.Host {
    typealias Root = ExactHost
    typealias Shared = RightShared
}
struct SwiftUnusedProvider: FfiSwiftExactHostBindingsCapabilities.Unused.Host {
    typealias Root = ExactHost
    typealias Unused = Bool
}
struct MainProvider: FfiSwiftExactHostBindingsCapabilities.Main.Host {
    typealias Root = ExactHost
    typealias Text = TextValue
    typealias Token = TokenValue
    typealias Flag = FlagValue
    typealias WideSigned = WideSignedValue
    typealias WideUnsigned = WideUnsignedValue
    typealias FloatBox = FloatBoxValue
    func echoText(_ arg0: TextValue) -> TextValue {
        arg0
    }

    func echoToken(_ arg0: TokenValue) -> TokenValue {
        arg0
    }

    func echoFlag(_ arg0: FlagValue) -> FlagValue {
        arg0
    }

    func makeChoice(_ arg0: TextValue) -> Api.MakeChoiceResult {
        ._0(arg0)
    }
}

struct ExactHost: FfiSwiftExactHostBindingsHost {
    typealias LeftProvider = SwiftLeftProvider
    typealias RightProvider = SwiftRightProvider
    typealias UnusedProvider = SwiftUnusedProvider
    var main: MainProvider { MainProvider() }
}

let package = FfiSwiftExactHostBindings.create(host: ExactHost())
typealias Api = FfiSwiftExactHostBindings.Package<ExactHost>.Main
let atomInput: TokenValue = TokenValue(raw: 9)
let atomOutput: TokenValue = ExactHost().main.echoToken(atomInput)
let exportedAtomInput: TokenValue = atomOutput
let exportedAtomOutput: TokenValue = package.main.keepToken(exportedAtomInput)
precondition(exportedAtomOutput == TokenValue(raw: 9))
let unitResult: KioUnit = package.main.discard(exportedAtomOutput)
_ = unitResult
let aliasCallback: (TextValue) -> TextValue = {
    (value: TextValue) -> TextValue in
    TextValue(raw: value.raw + " aliased")
}
let callbackResult: TextValue = package.main.applyText(aliasCallback, "callback")
precondition(callbackResult.raw == "callback aliased")
let collisionPair = package.main.pair("alias", TokenValue(raw: 10))
let memberOne: Api.AB = Api.AB(collisionPair)
let memberTwo: Api.A = Api.A(collisionPair)
_ = (memberOne, memberTwo)
requireExactHostContract(ExactHost.self, flag: false, unused: false, token: TokenValue(raw: 0))

precondition(package.left.keep(41).raw == 41)
precondition(package.left.literal().raw == 41)
precondition(package.left.apply({ value in LeftShared(integerLiteral: value.raw + 1) }, 41).raw == 42)
precondition(package.right.keep(42).raw == 42)
precondition(package.right.literal().raw == 42)
let duplicated = package.right.duplicate(43)
precondition(duplicated.head.raw == 43)
precondition(duplicated.tail.raw == 43)

precondition(package.main.roundtripText("borrowed").raw == "borrowed")
precondition(package.main.roundtripTextLiteral().raw == "direct literal")
precondition(package.main.keepToken(TokenValue(raw: 7)) == TokenValue(raw: 7))
precondition(package.main.applyText(
    { value in TextValue(raw: value.raw + " callback") },
    "direct"
).raw == "direct callback")

let pair = package.main.pair("pair", TokenValue(raw: 8))
precondition(pair.head.raw == "pair")
precondition(pair.tail == TokenValue(raw: 8))
let bundled = Api.Bundle(pair)
let unbundled = bundled.value
precondition(unbundled.head.raw == "pair")
precondition(unbundled.tail == TokenValue(raw: 8))
_ = Api.AB(pair)
_ = Api.A(pair)

switch package.main.textOrToken("sum") {
case ._0(let value):
    precondition(value.raw == "sum")
case ._1:
    preconditionFailure("unexpected token arm")
}

precondition(package.main.wideSignedMin().raw == Int128.min)
precondition(package.main.wideUnsignedMax().raw == UInt128.max)
precondition(package.main.floatRounded().raw.bitPattern == Double(Float(bitPattern: 0x4b80_0000)).bitPattern)
precondition(package.main.floatLiteral().raw == 1.25)
precondition(package.main.flagLiteral().raw)

precondition(package.main.choose(true, TokenValue(raw: 1), TokenValue(raw: 2)) == TokenValue(raw: 1))
precondition(package.main.choose(false, TokenValue(raw: 1), TokenValue(raw: 2)) == TokenValue(raw: 2))
precondition(package.main.chooseCall(true, TokenValue(raw: 3), TokenValue(raw: 4)) == TokenValue(raw: 3))
precondition(package.main.chooseHostCall(false, TokenValue(raw: 5), TokenValue(raw: 6)) == TokenValue(raw: 6))
precondition(package.main.chooseLet(false, TokenValue(raw: 7), TokenValue(raw: 8)) == TokenValue(raw: 8))
precondition(package.main.chooseLiteral(TokenValue(raw: 9), TokenValue(raw: 10)) == TokenValue(raw: 9))
precondition(package.main.chooseClosure(false, TokenValue(raw: 11), TokenValue(raw: 12)) == TokenValue(raw: 12))
precondition(package.main.chooseInferredClosure(true, TokenValue(raw: 15), TokenValue(raw: 16)) == TokenValue(raw: 15))
let destructured = package.main.flagPair(true, TokenValue(raw: 13))
precondition(package.main.chooseDestructured(destructured, TokenValue(raw: 14)) == TokenValue(raw: 13))

for truth in [false, true] {
    let left = FlagValue(raw: truth, tag: 41)
    let right = FlagValue(raw: !truth, tag: 73)
    precondition(package.main.andInline(left, right).tag == (truth ? 73 : 41))
    precondition(package.main.orInline(left, right).tag == (truth ? 41 : 73))
    var invoked = 0
    precondition(package.main.andCallback(left, { _ in
        invoked += 1
        return right
    }).tag == (truth ? 73 : 41))
    precondition(invoked == (truth ? 1 : 0))
    precondition(package.main.orCallback(left, { _ in
        invoked += 1
        return right
    }).tag == (truth ? 41 : 73))
    precondition(invoked == 1)
}
