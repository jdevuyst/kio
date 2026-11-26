import History
struct Host: HistoryHost {}
let pkg = History.create(host: Host())
let older: History.Package<Host>.Api.History_ = pkg.api.history_
let newer: History.Package<Host>.Api.History = pkg.api.history
_ = older.value()
_ = newer.value()
print("qualifier history ok")
