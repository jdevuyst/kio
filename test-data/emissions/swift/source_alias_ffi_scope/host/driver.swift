import ScopeTest

struct Host: ScopeTestHost {}
let pkg = ScopeTest.create(host: Host())
let value: ScopeTest.Package<Host>.Api.Slot = Product(_0: KioUnit(), _1: KioUnit())
let input: ScopeTest.Package<Host>.Api.Slot = value
let output: ScopeTest.Package<Host>.Api.Slot = pkg.api.echo(input)
let _: ScopeTest.Package<Host>.Api.Slot = output
typealias Api = ScopeTest.Package<Host>.Api
var calls = 0
let callback: Api.Callback = { slot in
    calls += 1
    return slot
}
let escaped: Api.Callback = pkg.api.keepCallback(callback)
precondition(calls == 0)
let choice: Api.Choice = pkg.api.keepChoice(._0(escaped(output)))
guard case ._0 = choice, calls == 1 else { fatalError("source aliases lost the callback or sum arm") }
print("source alias and FFI slots agree")
