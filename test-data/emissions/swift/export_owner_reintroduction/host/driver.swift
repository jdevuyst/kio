import History
struct Host: HistoryHost {}
let pkg = History.create(host: Host())
let api: History.Package<Host>.Api = pkg.api
let child: History.Package<Host>.Api.Child = api.child_
_ = api.child()
_ = child.value()
print("export owner history ok")
