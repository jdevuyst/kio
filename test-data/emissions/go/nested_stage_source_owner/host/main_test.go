package client_test

import (
	"testing"

	k "kio/pkg-stages"
)

type host struct {
	calls int
}

func (h *host) Relay(value k.RelayArg0) k.RelayResult {
	h.calls++
	return value
}

func TestStageBelongsToThePayloadField(t *testing.T) {
	h := &host{}
	pkg := k.New(h)
	starts := 0
	native := func() func(k.Value) k.Value {
		starts++
		return func(value k.Value) k.Value { return value }
	}

	input := k.RoundArg0{F0: k.Unit{}, F1: k.NewParcelF1Stage(h, native)}
	output := pkg.Api.Round(input)
	if h.calls != 1 || starts != 0 {
		t.Fatal("routing the record ran its deferred stage")
	}

	parcel := k.SelectParcelF1[k.KioIndexUnit](output.F1)
	mirror := k.SelectMirrorF1[k.KioIndexUnit](k.NewMirrorF1Stage(h, native))
	left := k.SelectDoubleF1[k.KioIndexUnit](k.NewDoubleF1Stage(h, native))
	right := k.SelectDoubleF2[k.KioIndexUnit](k.NewDoubleF2Stage(h, native))
	unit := k.UnitView()
	if unit.Unprepare(parcel(unit.Prepare(k.Unit{}))) != (k.Unit{}) ||
		unit.Unprepare(mirror(unit.Prepare(k.Unit{}))) != (k.Unit{}) ||
		unit.Unprepare(left(unit.Prepare(k.Unit{}))) != (k.Unit{}) ||
		unit.Unprepare(right(unit.Prepare(k.Unit{}))) != (k.Unit{}) || starts != 4 {
		t.Fatal("each declaration's stage must select once and preserve Unit")
	}
}
