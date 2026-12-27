import ScopeTest

struct Host: ScopeTestHost {}
let pkg = ScopeTest.create(host: Host())
let value: ScopeTest.Package<Host>.Api.Slot = Product(head: KioUnit(), tail: KioUnit())
let input: ScopeTest.Package<Host>.Api.Slot = value
let output: ScopeTest.Package<Host>.Api.Slot = pkg.api.echo(input)
let _: ScopeTest.Package<Host>.Api.Slot = output
typealias Api = ScopeTest.Package<Host>.Api
let record = Product<Api.Name, Api.Note>(name: KioUnit(), note: KioUnit())
let payment = Product<Api.Amount, Api.Code>(amount: record.name, code: record.note)
let _: KioUnit = payment.amount
let _: KioUnit = payment.code

let three = Product(tuple: (KioUnit(), KioUnit(), KioUnit()))
let (_, _, third) = three.asTuple3()
let four = Api.Envelope(Product(tuple: (third, third, third, third)))
let (_, _, _, last) = four.value.asTuple4()
let _: KioUnit = last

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
