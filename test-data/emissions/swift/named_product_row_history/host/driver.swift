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

let ends = Api.Ends(head_: "first", tail_: "last")
precondition(ends.head_ == ends.head.value && ends.tail_ == ends.tail.value)
let method = Api.Method(asTuple3_: "method", tail_: "last")
precondition(method.asTuple3_ == "method")
let triple = Api.Triple<Int>(tuple: (5, 13, 29))
let (a, b, c) = triple.asTuple3()
precondition(a == 5 && b == 13 && c == 29)

let firstLabel = Api.Label("first")
let before = Product<Api.Label, Api.Label>(_0: firstLabel, label: "older")
precondition(before.label == "older")
let after = Api.Tagged<Api.Label>(label_: "newer", _1: firstLabel)
precondition(after.label_ == "newer" && after.label == "first")

print("older field spelling survives an overlapping row and a disjoint row keeps its spelling")
