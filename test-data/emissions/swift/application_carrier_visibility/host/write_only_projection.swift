import CarrierControls

typealias Api = Package<Host>.Api

struct Host: CarrierControlsHost {}
let pkg = CarrierControls.create(host: Host())
let writeOnly = CarrierControls.Package<Host>.Api.WriteOnly(Api.Native_<KioUnit, KioUnit>(77))
let mixed = pkg.api.mixedVisibility(Product(_0: writeOnly, _1: ._1(Api.Native_<KioUnit, KioUnit>(99))))
_ = mixed._0.value
