package main

import (
	"fmt"

	k "store"
)

func main() {
	first, second := "first", "second"
	// The retired method and type disagree on Parcel's arity. Neither
	// reserves the name when the new owner declares Parcel.
	var _ k.ParcelIndex
	pkg := k.New[string](nil)
	var parcel k.Parcel[k.AtomIndex[int]] = k.UnsafeParcelFromNative[k.AtomIndex[int]](&second)
	parcelView := pkg.After.ParcelView[k.AtomIndex[int]]()
	if parcelView.Unprepare(parcelView.Prepare(parcel)).UnsafeNative() != &second {
		panic("the new owner's parcel lost its payload")
	}
	var _ k.UnsafeBoxFromNative
	var original k.Box[int] = k.UnsafeBoxFromNative_[int](&first)
	var added k.Box_[int] = k.UnsafeBoxFromNative__[int](&second)
	if pkg.Before.Keep(original).UnsafeNative() != &first ||
		pkg.After.Keep(added).UnsafeNative() != &second {
		panic("native storage identity changed")
	}
	firstIndexed := k.UnsafeBoxFromNative_[k.AtomIndex[int]](&first)
	secondIndexed := k.UnsafeBoxFromNative__[k.AtomIndex[int]](&second)
	firstView := pkg.Before.BoxView[k.AtomIndex[int]]()
	secondView := pkg.After.BoxView[k.AtomIndex[int]]()
	if firstView.Unprepare(firstView.Prepare(firstIndexed)).UnsafeNative() != &first ||
		secondView.Unprepare(secondView.Prepare(secondIndexed)).UnsafeNative() != &second {
		panic("typed view changed declaration ownership")
	}
	pkg.Before.ConsumeLookupCallbackView_()
	view := pkg.Before.ConsumeLookupCallbackView()
	calls := 0
	prepared := view.Prepare(func() k.Unit {
		calls++
		return k.Unit{}
	})
	callback := view.Unprepare(prepared)
	if calls != 0 {
		panic("acquiring the callback view ran the callback")
	}
	callback()
	if calls != 1 {
		panic("view selected the wrong native callback")
	}
	pkg.Before.Detail()
	cellView := pkg.Before.Detail_.CellView()
	if cellView.Unprepare(cellView.Prepare("preserved owner")) != "preserved owner" {
		panic("codec-only module displaced an older callable")
	}
	fmt.Println("source carrier names and history ok")
}
