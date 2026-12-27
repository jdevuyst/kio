import History
struct Host: HistoryHost {}
let pkg = History.create(host: Host())
let value = pkg.api.pair(Product(head: KioUnit(), tail: KioUnit()))
_ = value
_ = pkg.api.product.value()
print("namespace support ok")
