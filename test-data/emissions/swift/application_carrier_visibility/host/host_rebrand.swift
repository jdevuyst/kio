import CarrierControls

struct One: CarrierControlsHost {}
struct Two: CarrierControlsHost {}
let pkg = CarrierControls.create(host: One())
let value = pkg.api.opaque(42, "opaque")
let wrong: Package<Two>.Api.Opaque<Int, String> = value
