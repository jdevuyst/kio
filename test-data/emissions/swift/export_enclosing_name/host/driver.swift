import History
struct Host: HistoryHost {}
let pkg = History.create(host: Host())
let namespace: History.Package<Host>.History = pkg.history
_ = namespace.value()
print("enclosing namespace ok")
