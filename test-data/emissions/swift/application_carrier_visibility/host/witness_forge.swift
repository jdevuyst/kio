import CarrierControls

struct One: CarrierControlsHost {}
let forged = KioNativeConstructor<Package<One>.Api.OpaqueConstructor>()
