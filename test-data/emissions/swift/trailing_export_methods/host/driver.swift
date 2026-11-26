import TrailingExportMethods
struct Host: TrailingExportMethodsHost {}
let p = TrailingExportMethods.create(host: Host())
p.api.fooBar(); print("plain")
p.api.fooBar_(); print("one")
p.api.fooBar__(); print("two")
p.api._fooBar_(); print("leading")
precondition(p.api.identity_(Int32(17)) == 17)
precondition(p.api.identity__(Int32(23)) == 23)
print("generic")
