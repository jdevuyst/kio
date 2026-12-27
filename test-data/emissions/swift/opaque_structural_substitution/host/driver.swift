import OpaqueSubstitution

typealias Api = Package<Host>.Api

struct HostBox<T> {
    fileprivate let payload: T
    init(_ payload: T) { self.payload = payload }
}

struct MacroTypes: OpaqueSubstitutionCapabilities.Macros.Testapi.Host {
    typealias Root = Host
    typealias String = Swift.String
    typealias I32 = Swift.Int32
    typealias Int = Swift.Int32
    typealias Bool = Swift.Bool
}

struct ApiProvider: OpaqueSubstitutionCapabilities.Api.Host {
    typealias Root = Host
    typealias Number = Int32
    typealias Flag = Bool
    let host: Host

    func unbox<T>(_ boxed: Api.Box<T>) -> T {
        host.unboxCalls += 1
        return boxed.value(as: HostBox<T>.self).payload
    }

    func consume(_ number: Int32, _ flag: Bool) -> Int32 {
        host.consumed.append((number, flag))
        return number
    }

    func pack<T>(_ value: T) -> Api.Box<T> {
        host.packCalls += 1
        return .init(HostBox(value))
    }

    func typeStage() { host.typeStages += 1 }
    func valueStage() { host.valueStages += 1 }
}

final class Host: OpaqueSubstitutionHost {
    typealias MacrosTestapiProvider = MacroTypes
    var api: ApiProvider { ApiProvider(host: self) }
    var unboxCalls = 0
    var consumed: [(Int32, Bool)] = []
    var packCalls = 0
    var typeStages = 0
    var valueStages = 0
}

let host = Host()
let pkg = OpaqueSubstitution.create(host: host)
let direct: Api.Box<Product<Int32, Bool>> =
    .init(HostBox(Product<Int32, Bool>(head: 173, tail: true)))
let relayed: Api.Box<Product<Int32, Bool>> =
    .init(HostBox(Product<Int32, Bool>(head: 291, tail: false)))

precondition(pkg.api.direct(direct) == 173)
precondition(pkg.api.throughRelay(relayed) == 291)
precondition(host.unboxCalls == 2)
precondition(host.consumed.count == 2)
precondition(host.consumed[0].0 == 173 && host.consumed[0].1)
precondition(host.consumed[1].0 == 291 && !host.consumed[1].1)

let product: Api.Box<Product<Int32, Bool>> = pkg.api.productOutput(413, true)
let productValue = product.value(as: HostBox<Product<Int32, Bool>>.self).payload
precondition(productValue.head == 413 && productValue.tail)

// The unselected alternative has no payload from which its native type could
// be guessed. Both exact host-owned boxes must still contain the right sum.
let absentBool: Api.Box<Sum<Int32, Bool>> = pkg.api.leftBox(Int32(517))
let absentString: Api.Box<Sum<Int32, String>> = pkg.api.leftBox(Int32(619))
switch absentBool.value(as: HostBox<Sum<Int32, Bool>>.self).payload {
case ._0(let value): precondition(value == 517)
case ._1: preconditionFailure("wrong Bool sum branch")
}
switch absentString.value(as: HostBox<Sum<Int32, String>>.self).payload {
case ._0(let value): precondition(value == 619)
case ._1: preconditionFailure("wrong String sum branch")
}

let boxedReader = pkg.api.capturedReader(Product(head: Int32(723), tail: false))
let nativeReader = boxedReader.value(as: HostBox<OpaqueSubstitution.Package<Host>.Api.UnpackReaderResult>.self).payload
let reader = pkg.api.unpackReader(boxedReader)
precondition(host.typeStages == 0 && host.valueStages == 0)
let first = nativeReader.specialize(asKioType: Int32.self)
precondition(host.typeStages == 1 && host.valueStages == 0)
let firstResult = first(1)
precondition(firstResult.head == 723 && !firstResult.tail)
precondition(host.typeStages == 1 && host.valueStages == 1)
let second = reader.specialize(asKioType: Bool.self)
precondition(host.typeStages == 2 && host.valueStages == 1)
let secondResult = second(true)
precondition(secondResult.head == 723 && !secondResult.tail)
precondition(host.typeStages == 2 && host.valueStages == 2)
precondition(host.packCalls == 4 && host.unboxCalls == 3)
print("opaque structural substitution ok")
