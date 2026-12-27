import CarrierControls

struct One: CarrierControlsHost {}
let pkg = CarrierControls.create(host: One())
typealias Api = CarrierControls.Package<One>.Api

let _: KioUnit = Api.BothConstructor().value
let _: KioUnit = Api.BoxConstructor().value

let chain = Api.Chain(._1(Api.Chain(._0(KioUnit()))))
guard case ._1(let tail) = chain.value, case ._0 = tail.value else {
    preconditionFailure("wrong recursive nominal payload")
}

let opaque = pkg.api.opaque(42, "opaque")
let transported: Api.Opaque<Int, String> = opaque

let input = Api.Both<KioUnit, String>(Product(head: KioUnit(), tail: "partial"))
let flat: KioApply2<Api.BothConstructor_, KioUnit, String> = input
let grouped: KioApply1<KioApply1<Api.BothConstructor_, KioUnit>, String> = flat
let mapping = pkg.api.partial().value
let output = mapping.specialize(asKioType: String.self)(grouped)
precondition(output.value.tail == "partial")

let packet = pkg.api.relayPacket(Api.Packet<String>(Product(head: "tag", tail: 42)))
_ = packet.value

struct Two: CarrierControlsHost {}
typealias Alternate = CarrierControls.Package<Two>.Api

let nativeConstructor = Api.NativeConstructor.constructor.applying(Int.self)
let native: KioApply2<Api.NativeConstructor, Int, String> =
    nativeConstructor.lift([1, 2, 3])
let sameNativeType: Alternate.Native_<Int, String> = native
precondition(Alternate.NativeConstructor.constructor.applying(Int.self).project(sameNativeType, as: [Int].self) == [1, 2, 3])
precondition(type(of: pkg.api.native) == Api.Native.self)
let _: KioUnit = pkg.api.native.echo()
let carrier = Api.Native_<Int, String>([4, 5])
precondition(pkg.api.echoNative(carrier).value(as: [Int].self) == [4, 5])

typealias Atom = Api.Native_<KioUnit, KioUnit>

struct ProductStorage {
    let value: Api.ProductValueResult
}

struct SumStorage {
    let value: Api.SumValueResult
}

func checkProduct(_ value: Api.ProductValueResult) {
    let (first, second, third) = value.asTuple3()
    precondition(first.value(as: Int.self) == 11)
    precondition(second.value(as: Int.self) == 22)
    precondition(third.value(as: Int.self) == 33)
}

func checkSum(_ value: Api.SumValueResult, _ index: Int) {
    switch value {
    case ._0(let atom): precondition(index == 0 && atom.value(as: Int.self) == 11)
    case ._1(._0(let atom)): precondition(index == 1 && atom.value(as: Int.self) == 22)
    case ._1(._1(let atom)): precondition(index == 2 && atom.value(as: Int.self) == 33)
    }
}

var events: [String] = []
let payload = pkg.api.productValue(Atom(11), Atom(22), Atom(33))
let fields = payload.asTuple3()
checkProduct(.init(tuple: fields))
let (first, pair) = payload.asTuple2()
checkProduct(pkg.api.prepend(first, pair))
let (left, last) = pkg.api.nested(.init(tuple: (fields.0, fields.1)), fields.2).asTuple2()
checkProduct(Product(tuple: (left.head, left.tail, last)))
let quad = pkg.api.quad(first, pair.head, pair.tail, Atom(44))
let four = quad.asTuple4()
let third: Atom = four.2
precondition(third.value(as: Int.self) == 33)
precondition(four.3.value(as: Int.self) == 44)
let withPair = pkg.api.prepend(first, payload)
let (_, _, rest) = withPair.asTuple3()
precondition(rest.head.value(as: Int.self) == 22 && rest.tail.value(as: Int.self) == 33)
let packProduct: (Api.ProductValueResult) -> Api.Box<Api.ProductValueResult> = { value in
    checkProduct(value)
    events.append("pack-product")
    return .init(ProductStorage(value: value))
}
let readProduct: (Api.Box<Api.ProductValueResult>) -> Api.ProductValueResult = { value in
    let stored = value.value(as: ProductStorage.self)
    checkProduct(stored.value)
    events.append("read-product")
    return stored.value
}
let productResult: Api.ProductValueResult =
    pkg.api.concreteProductRoundtrip(packProduct, readProduct, payload)
checkProduct(productResult)
precondition(events == ["pack-product", "read-product"])

let boxConstructor = Api.BoxConstructor_.constructor
let applied: KioApply1<Api.BoxConstructor_, Api.ProductValueResult> = boxConstructor.lift(payload)
let projected = boxConstructor.project(pkg.api.abstractBox(applied), as: Api.ProductValueResult.self)
checkProduct(projected)

let writeOnly = Api.WriteOnly(Atom(77))
let readOnly = pkg.api.makeReadOnly(Atom(88))
let mixed = pkg.api.mixedVisibility(Product(tuple: (writeOnly, ._0(readOnly))))
switch mixed.tail {
case ._0(let visible): precondition(visible.value.value(as: Int.self) == 88)
case ._1: preconditionFailure("wrong mixed-visibility branch")
}
let alternate = pkg.api.mixedVisibility(Product(head: writeOnly, tail: ._1(Atom(99))))
switch alternate.tail {
case ._0: preconditionFailure("wrong mixed-visibility branch")
case ._1(let value): precondition(value.value(as: Int.self) == 99)
}

let sums: [Api.SumValueResult] = [._0(Atom(11)), ._1(._0(Atom(22))), ._1(._1(Atom(33)))]
for (index, payload) in sums.enumerated() {
    let packSum: (Api.SumValueResult) -> Api.Box<Api.SumValueResult> = { value in
        checkSum(value, index)
        events.append("pack-sum-\(index)")
        return .init(SumStorage(value: value))
    }
    let readSum: (Api.Box<Api.SumValueResult>) -> Api.SumValueResult = { value in
        let stored = value.value(as: SumStorage.self)
        checkSum(stored.value, index)
        events.append("read-sum-\(index)")
        return stored.value
    }
    let result: Api.SumValueResult = pkg.api.concreteSumRoundtrip(packSum, readSum, payload)
    checkSum(result, index)
}
precondition(events == [
    "pack-product", "read-product",
    "pack-sum-0", "read-sum-0",
    "pack-sum-1", "read-sum-1",
    "pack-sum-2", "read-sum-2",
])
print("application carriers ok")
