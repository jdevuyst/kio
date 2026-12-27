import CallbackProbe

struct App: CallbackProbeHost {}
typealias Api = Package<App>.Api

struct Callback: Api.IdentityImplementation {
    typealias H = App

    func specialize<T>(_: T.Type) -> Api.IdentitySpecialized<T> {
        { $0 }
    }
}

struct InlineCallback: Api.ApplyCallbackImplementation {
    typealias H = App

    func specialize<T>(_: T.Type) -> Api.ApplyCallbackSpecialized<T> {
        { $0 }
    }
}

struct FirstStage: Api.FirstStageImplementation {
    typealias H = App

    func specialize<T>(_: T.Type) -> Api.FirstStageNext<T> {
        Api.FirstStageNext<T>(PickFirst<T>())
    }
}

struct PickFirst<Outer>: Api.FirstStageNextImplementation {
    typealias H = App
    typealias Outer0 = Outer
    typealias Outer1 = Outer

    func specialize<T>(_: T.Type) -> (Product<Outer, T>) -> Outer {
        { $0.head }
    }
}

typealias Archive = Package<App>.Archived

struct ArchivedCallback: Archive.ArchivedIdentityImplementation {
    typealias H = App
    typealias Outer0 = KioUnit

    func specialize<T>(_: T.Type) -> (Product<KioUnit, T>) -> T { { $0.tail } }
}

struct ArchivedProvider: CallbackProbeCapabilities.Archived.Host {
    typealias Root = App

    func old(_ callback: Archive.ArchivedIdentity<KioUnit>) -> Archive.ArchivedIdentity<KioUnit> {
        callback
    }
}

func retired<P: CallbackProbeCapabilities.Archived.Host>(
    _ provider: P, _ callback: Archive.ArchivedIdentity<KioUnit>
) -> Archive.ArchivedIdentity<KioUnit> where P.Root == App {
    provider.old(callback)
}

let package = create(host: App())
let callback = Api.Identity(Callback())
let renamed: Api.ApplyCallback_ = callback
let independent = Api.ApplyCallback(InlineCallback())
let inline: Api.ApplyResult = package.api.apply(independent)
precondition(package.api.echo(renamed).specialize(asKioType: Int.self)(31) == 31)
let archived = Archive.ArchivedIdentity<KioUnit>(ArchivedCallback())
precondition(retired(ArchivedProvider(), archived).specialize(asKioType: Int.self)(Product(head: KioUnit(), tail: 53)) == 53)
let staged = package.api.adopt(Api.FirstStage(FirstStage()))
precondition(staged.specialize(asKioType: String.self).specialize(asKioType: Int.self)(Product(head: "first", tail: 71)) == "first")
let echoed: Api.Identity = package.api.echo(inline)
final class CallbackStorage {
    let callback: Api.Identity
    init(_ callback: Api.Identity) { self.callback = callback }
}
let storage = CallbackStorage(echoed)
let boxed = Api.Box<Api.Identity>(storage)
let returned: Api.Box<Api.Identity> = package.api.keep(boxed)
let selected = returned.value(as: CallbackStorage.self)
precondition(selected === storage)
let recovered = selected.callback
precondition(recovered.specialize(asKioType: Int.self)(42) == 42)
precondition(recovered.specialize(asKioType: String.self)("text") == "text")
precondition(package.api.apply(callback).specialize(asKioType: Int.self)(17) == 17)
print("Swift readable callbacks preserve transport")
