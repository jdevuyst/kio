import ContactProbe

struct Provider: ContactProbeCapabilities.Api.Host {
    typealias Root = Host
    typealias Text = String
}
struct Host: ContactProbeHost {
    typealias ApiProvider = Provider
}
final class Storage<T> {
    let value: T
    init(_ value: T) { self.value = value }
}
typealias Api = ContactProbe.Package<Host>.Api
let pkg = ContactProbe.create(host: Host())
let contact = Api.Contact(name: "Ada", email: "ada@example.test")
precondition(contact.name == "Ada" && contact.email == "ada@example.test")
let inferred = pkg.api.keepUnnamed(.init(name: "direct", email: "direct@example.test"))
precondition(inferred.name == "direct" && inferred.email == "direct@example.test")
let storage = Storage(contact)
let boxed = Api.Box<Api.Contact>(storage)
let throughTypes = pkg.api.wholeBox(pkg.api.productBox(pkg.api.concreteBox(boxed)))
precondition(throughTypes.value(as: Storage<Api.Contact>.self) === storage)
precondition(pkg.api.byAlias(boxed).value(as: Storage<Api.Contact>.self) === storage)
let identity: Api.Contact = pkg.api.identity(contact)
precondition(identity.email == contact.email)
let aliased: ContactProbe.Package<Host>.Records.ContactAlias = identity
precondition(aliased.name == contact.name)

let nested = Api.ContactWith<Api.Contact>(name: "primary", _1: contact)
let nestedStorage = Storage(nested)
let boxedNested = Api.Box<Api.ContactWith<Api.Contact>>(nestedStorage)
let nestedResult = pkg.api.byRowAlias(boxedNested)
precondition(nestedResult.value(as: Storage<Api.ContactWith<Api.Contact>>.self) === nestedStorage)

let three = Api.WithThree(name: "Ada", email: "ada@example.test", secret: "concealed")
let fields: (Api.Name, Api.Email, Api.Secret) = three.asTuple3()
let rebuilt = Api.WithThree(tuple: fields)
precondition(rebuilt.name == "Ada" && rebuilt.email == "ada@example.test")
let _: Api.Secret = rebuilt.secret
let threeStorage = Storage(three)
let boxedThree = Api.Box<Api.WithThree>(threeStorage)
let throughThreeTypes = pkg.api.wholeBox(pkg.api.productBox(pkg.api.concreteBox3(boxedThree)))
precondition(throughThreeTypes.value(as: Storage<Api.WithThree>.self) === threeStorage)
precondition(three.name == "Ada" && three.email == "ada@example.test")

let writeOnly = Api.WithSecret(name: "Ada", secret: "concealed")
let _: Api.Secret = writeOnly.secret
let protected = pkg.api.makeProtected("inspect")
let readOnly = Api.WithProtected(name: "Ada", protected: protected)
precondition(readOnly.protected == "inspect")

let repeated = pkg.api.repeatNames(Api.Repeated(name: "first", apiName: "second", _2: "third"))
precondition(repeated.name == "first" && repeated.apiName == "second" && repeated._2 == "third")

let wrapped = Api.WrappedRow(wrapped: contact, secret: "concealed")
precondition(wrapped.wrapped.name == contact.name)
let wrappedStorage = Storage(wrapped)
let boxedWrapped = Api.Box<Api.WrappedRow>(wrappedStorage)
let throughWrappedTypes = pkg.api.wholeBox(pkg.api.productBox(pkg.api.wrappedBox(boxedWrapped)))
precondition(throughWrappedTypes.value(as: Storage<Api.WrappedRow>.self) === wrappedStorage)

struct ToAny: Api.PackedResultNextArgumentImplementation {
    typealias H = Host
    typealias Outer0 = Any
    func specialize<T>(_: T.Type) -> (T) -> Any { { $0 } }
}
let packed = pkg.api.keepPacket(Api.PackedRow(name: "Ada", packed: 73))
let unpacked = packed.packed.specialize(asKioType: Any.self)
let continuation = Api.PackedResultNextArgument<Any>(ToAny())
precondition(unpacked(continuation) as? Int == 73)
let standalone = Api.Packed(173)
precondition(standalone.value.specialize(asKioType: Any.self)(continuation) as? Int == 173)

final class OrdinaryNative {}
let ordinary = OrdinaryNative()
precondition(pkg.api.identity(ordinary) === ordinary)
let ordinaryStorage = Storage(ordinary)
let ordinaryBox = Api.Box<OrdinaryNative>(ordinaryStorage)
precondition(pkg.api.wholeBox(ordinaryBox).value(as: Storage<OrdinaryNative>.self) === ordinaryStorage)

final class NativeText: ExpressibleByStringLiteral {
    let content: String
    init(stringLiteral value: String) { content = value }
}
struct NativeProvider: ContactProbeCapabilities.Api.Host {
    typealias Root = NativeHost
    typealias Text = NativeText
}
struct NativeHost: ContactProbeHost {
    typealias ApiProvider = NativeProvider
}
let name: NativeText = "Ada"
let email: NativeText = "ada@example.test"
let custom = ContactProbe.Package<NativeHost>.Api.Contact(name: name, email: email)
precondition(custom.name === name && custom.email === email)

print("named rows retain exact Product identity and public member directions")

func retainedRule(capturing token: String) -> Api.Rule {
    let transform = Api.Transform { "\($0)-\(token)" }
    return Api.Rule(transform: transform.value, label: "rule")
}
let kept = pkg.api.keep(retainedRule(capturing: "captured"))
precondition(kept.transform("value") == "value-captured")
precondition(kept.label == "rule")
print("Swift named rows preserve escaping closure fields")
