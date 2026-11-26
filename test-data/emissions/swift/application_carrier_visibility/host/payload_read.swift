import CarrierControls

struct One: CarrierControlsHost {}
let pkg = CarrierControls.create(host: One())
let value = pkg.api.opaque(42, "opaque")
let leaked: Int = value.value(as: Int.self)
