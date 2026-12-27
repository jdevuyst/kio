import RowProbe

struct Host: RowProbeHost {}
typealias Api = Package<Host>.Api
let package = create(host: Host())
let row = Api.Wide<Int>(
    field1: 1, field2: 2, field3: 3, field4: 4, field5: 5,
    field6: 6, field7: 7, field8: 8, field9: 9, field10: package.api.makeField10(10),
    field11: 11, field12: 12, field13: 13, field14: 14, field15: 15,
    field16: 16, field17: 17, field18: 18, field19: 19, field20: 20
)
let returned: Api.Wide<Int> = package.api.generic(package.api.keep(row))
precondition(returned.field1 == 1 && returned.field10 == 10 && returned.field19 == 19 && package.api.revealLast(returned.field20) == 20)
let canonical = returned.asTuple20().1
precondition(canonical.value == 2)
print("wide named product row ok")
