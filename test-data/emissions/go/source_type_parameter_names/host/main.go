package main

import (
	"fmt"

	"kio/pkg-owned"
)

type host struct{ calls int }

func (h *host) Exchange(value owned.Value) owned.Value {
	h.calls++
	return value
}

func main() {
	h := &host{}
	pkg := owned.New[string](h)
	if pkg.Api.Identity(17) != 17 || h.calls != 1 || pkg.Api.Reserve("source") != "source" {
		panic("generic calls failed to preserve their respective values")
	}
	if pkg.Api.Spare(11) != 11 {
		panic("an unrelated generated-family spelling changed its binding")
	}
	row := pkg.Api.Reshape(19, "reordered")
	if row.F0 != "reordered" || row.F1 != 19 {
		panic("interleaved binders changed product positions")
	}
	empty := owned.NewListMkArg0Case1[owned.KioIndexUnit](owned.Unit{})
	list := pkg.Api.Keep(pkg.Api.List.Mk(empty))
	if _, ok := pkg.Api.Inspect(list).Case().(owned.InspectResultCase1[owned.KioIndexUnit]); !ok {
		panic("indexed recursive result changed its type or case")
	}
	if _, ok := pkg.Api.Later(list)().Case().(owned.LaterResultCallbackResultCase1[owned.KioIndexUnit]); !ok {
		panic("recursive result lost its selected index in a returned closure")
	}
	if pkg.Api.Repeat(23, "shadowed") != "shadowed" {
		panic("repeated source names changed distinct type bindings")
	}
	fmt.Println("generic Go methods retained their type bindings")
}
