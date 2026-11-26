package main

import (
	"fmt"

	api "kio/pkg-demo"
)

type stored[T any] struct{ value T }

func choose[A, B any](pkg *api.Package, value B) B {
	type row = api.KioFacade_Sum_K2_B5_LabelB4_Rank_Row[A, B]
	selected := api.NewKioSum_Rank[row](value)
	box := pkg.Api.Keep(stored[api.KioSum[row]]{selected})
	return box.value.Case().(api.KioSum_Rank_Case[row, B]).Value()
}

func main() {
	pkg := api.New(struct{}{})
	verifyNamedGenericArms(pkg)
	fields := api.LookupArg0RecordValue{F0: api.Unit{}, F1: api.Unit{}}
	record := api.Record{Label: fields.F0, Rank: fields.F1}
	result := pkg.Api.Lookup(api.NewLookupResultRecord(record))
	if result.Case().(api.LookupResultRecord).Value() != record {
		panic("record arm")
	}
	calls := 0
	callback := choose[api.Unit](pkg, func() api.Unit {
		calls++
		return api.Unit{}
	})
	if calls != 0 {
		panic("transport executed the callback")
	}
	callback()
	if calls != 1 {
		panic("selected callback")
	}
	fmt.Println("ok")
}
