import NominalConstructorHistory

struct App: NominalConstructorHistoryHost {}
typealias Api = Package<App>.Api
let pkg = create(host: App())

let box: KioApply1<Api.BoxConstructor, Int> = Api.BoxConstructor.constructor.lift("hello")
precondition(box.value(as: String.self) == "hello")
let wrap: KioApply1<Api.WrapConstructor, Int> = Api.Wrap<Int>(23)
precondition(pkg.api.echo(wrap).value == 23)
let _: KioUnit = Api.BoxConstructor_().value
let _: KioUnit = Api.WrapConstructor_().value
print("nominal constructor history ok")
