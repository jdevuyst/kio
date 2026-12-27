import CarrierControls

typealias Api = Package<Host>.Api

struct Host: CarrierControlsHost {}
let pkg = CarrierControls.create(host: Host())
let writeOnly = CarrierControls.Package<Host>.Api.WriteOnly(Api.Native_<KioUnit, KioUnit>(77))
let mixed = pkg.api.mixedVisibility(Product(head: writeOnly, tail: ._1(Api.Native_<KioUnit, KioUnit>(99))))
switch mixed.tail {
case ._0: break
case ._1(let raw): _ = CarrierControls.Package<Host>.Api.ReadOnly(raw)
}
