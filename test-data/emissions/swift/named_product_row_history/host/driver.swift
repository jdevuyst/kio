import History

struct Provider: HistoryCapabilities.Api.Host {
    typealias Root = Host
    typealias Text = String
}

struct Host: HistoryHost {
    typealias ApiProvider = Provider
}

typealias Api = History.Package<Host>.Api
typealias Other = History.Package<Host>.Other
typealias Name = Api.Name

let first = Name("first")
let older = Api.Older<Name>(_0: first, name: "older")
precondition(older.name == "older")

let newer = Api.Newer<Name>(name_: "newer", _1: first)
precondition(newer.name_ == "newer" && newer.name == "first")

let disjoint = Other.Disjoint<Name>(_0: first, name: "disjoint")
precondition(disjoint.name == "disjoint" && disjoint.name_ == "first")

print("older field spelling survives an overlapping row and a disjoint row keeps its spelling")
