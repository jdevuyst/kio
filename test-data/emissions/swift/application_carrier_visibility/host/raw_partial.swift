import CarrierControls

struct One: CarrierControlsHost {}
let forged = KioApply1<KioApply1<Package<One>.Api.OpaqueConstructor, Int>, String>(42)
