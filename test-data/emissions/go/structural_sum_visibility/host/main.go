package main

import (
	"fmt"

	api "demo"
)

// The first version already assigned the short names to the shapes
// and their indices. The second version adds these aliases.
var _ = api.NewSumRank_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.SumRankCase_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.RankLabelProduct_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.LabelRankRow_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.LabelRankProduct_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.LabelRankRowIndex_{F0: api.Unit{}, F1: api.Unit{}}
var _ = api.LabelRankProductIndex_{F0: api.Unit{}, F1: api.Unit{}}

type stored[T any] struct{ value T }

func choose[A, B any](pkg *api.Package, value B) B {
	type row = api.LabelRankRow[A, B]
	selected := api.NewSumRank[row](value)
	box := pkg.Api.Keep(stored[api.KioSum[row]]{selected})
	return box.value.Case().(api.SumRankCase[row, B]).Value()
}

func main() {
	pkg := api.New(struct{}{})
	verifyNamedGenericArms(pkg)
	verifyProductFields(pkg)
	// Only the original grouped parameter needs this product.
	pkg.Api.Accept(api.RankLabelProduct[api.Unit, api.Unit]{})
	var shared api.ChooseValue = api.NewChooseValueRank(api.Unit{})
	_ = pkg.Api.Choose(pkg.Api.Again(shared))
	fields := api.LookupValueRecordValue{F0: api.Unit{}, F1: api.Unit{}}
	var record api.Record = api.LabelRankProduct[api.Unit, api.Unit]{Label: fields.F0, Rank: fields.F1}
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
