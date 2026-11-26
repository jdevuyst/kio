import CallbackProbe

struct App: CallbackProbeHost {}
typealias Api = Package<App>.Api

struct Invalid: Api.IdentityImplementation {
    typealias H = App
    func specialize<T>(_: T.Type) -> (T) -> Int { { _ in 0 } }
}
