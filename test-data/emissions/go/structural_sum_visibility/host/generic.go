package main

import api "demo"

func verifyNamedGenericArms(pkg *api.Package) {
	type unit = api.UnitIndex
	box := pkg.Api.BoxUnit()
	pair := api.Pair[unit, string]{Box: box, Label: "typed"}
	reply := api.NewReplyPair[string, unit](pair)
	if reply.Case().(api.ReplyPair[string, unit]).Value().Label != "typed" {
		panic("reordered row arguments")
	}

	marked := api.Marked[api.Unit, unit, string]{Box: box, Label: "phantom"}
	phantom := api.NewPhantomMarked[string, unit](marked)
	if phantom.Case().(api.PhantomMarked[string, unit]).Value().Label != "phantom" {
		panic("unused source type argument")
	}

	type callback = func() func(string) func(api.Value) string
	calls := 0
	var stage callback = func() func(string) func(api.Value) string {
		calls++
		return func(label string) func(api.Value) string {
			return func(api.Value) string { return label }
		}
	}
	staged := api.NewCapturedPair[string, unit](api.Pair[unit, callback]{Box: box, Label: stage})
	native := staged.Case().(api.CapturedPair[string, unit]).Value().Label
	if calls != 0 || native()("capture")(api.Atom[int](1)) != "capture" || calls != 1 {
		panic("captured generic callback")
	}
}

func verifyProductFields(pkg *api.Package) {
	unit := api.Unit{}
	box := pkg.Api.BoxUnit()
	repeated := pkg.Api.Repeated(api.RepeatedX{Label: unit, ApiLabel: unit, F2: unit})
	pkg.Api.Numbered(api.NumberedX{F1: repeated.ApiLabel, Rank: repeated.F2})

	// The positional F1 and the literal F1_ get their preferred spellings.
	collision := pkg.Api.Collision(api.CollisionX{F1__: box, F1: unit, F1_: unit})
	// The bare ApiLabel takes priority over the qualified api.Label.
	qualified := pkg.Api.Qualified(api.QualifiedX{Label: unit, ApiLabel_: collision.F1__, ApiLabel: unit})
	var _ api.Box[api.UnitIndex] = qualified.ApiLabel_
}
