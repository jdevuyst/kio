import History
struct Host: HistoryHost {}
let pkg = History.create(host: Host())
let value = pkg.api.pair(Product(_0: KioUnit(), _1: KioUnit()))
_ = value
_ = pkg.api.product.value()
print("namespace support ok")
