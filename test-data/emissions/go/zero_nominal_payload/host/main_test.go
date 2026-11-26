package client_test

import (
	"testing"

	k "kio/pkg-zero"
)

func TestConstructedValues(t *testing.T) {
	api := k.New[any](nil).Api
	seal := api.MakeSeal()
	if api.Seal.Get(seal) != (k.Unit{}) || api.OpenHidden(api.MakeHidden()) != (k.Unit{}) {
		t.Fatal("constructed Unit payload")
	}
	if api.Box.Get(api.MakeBox(nil)) != nil {
		t.Fatal("constructed nil interface")
	}
	var pointer *int
	if got, ok := api.Box.Get(api.MakeBox(pointer)).(*int); !ok || got != nil {
		t.Fatal("constructed typed nil pointer")
	}
	choice := api.KeepChoice(k.NewChoiceBox[any](api.MakeBox(nil)))
	if api.Box.Get(choice.Case().(k.ChoiceBox[any]).Value()) != nil {
		t.Fatal("constructed first arm")
	}
	var nested k.Nested[any]
	row := nested.Case().(k.NestedCase1[any]).Value()
	row.Box, row.F1 = api.MakeBox(nil), "companion"
	selected := api.KeepNested(k.NewNestedCase1[any](row)).Case().(k.NestedCase1[any]).Value()
	if api.Box.Get(selected.Box) != nil || selected.F1 != "companion" {
		t.Fatal("constructed nested nominal")
	}
}

func TestZeroSumSelectsFirst(t *testing.T) {
	api := k.New[any](nil).Api
	var choice k.Choice[any]
	if choice.Case().(k.ChoiceBox[any]).Value() != (k.Box{}) {
		t.Fatal("first arm should contain the zero Box")
	}
	var maybe k.Maybe
	if unit := api.KeepMaybe(maybe).Case().(k.MaybeCase1).Value(); unit != (k.Unit{}) {
		t.Fatal("the zero of a Unit first arm is usable")
	}
	var reversed k.Reversed[any]
	if result := api.KeepReversed(reversed).Case().(k.ReversedCase1[any]).Value(); result != nil {
		t.Fatal("the zero of the native first arm is a valid nil payload")
	}
}

func TestZeroCannotSupplyNominal(t *testing.T) {
	api := k.New[any](nil).Api
	var choice k.Choice[any]
	var nested k.Nested[any]
	for _, test := range []struct {
		name string
		use  func()
	}{
		{"project host payload", func() { api.Box.Get(k.Box{}) }},
		{"project Unit nominal", func() { api.Seal.Get(api.KeepSeal(k.Seal{})) }},
		{"project opaque nominal inside Kio", func() { api.OpenHidden(api.KeepHidden(k.Hidden{})) }},
		{"first arm", func() { api.Box.Get(api.KeepChoice(choice).Case().(k.ChoiceBox[any]).Value()) }},
		{"nested first arm", func() { api.Box.Get(api.KeepNested(nested).Case().(k.NestedCase1[any]).Value().Box) }},
	} {
		t.Run(test.name, func(t *testing.T) {
			defer func() {
				if recover() == nil {
					t.Error("zero carrier supplied a Kio nominal")
				}
			}()
			test.use()
		})
	}
}
