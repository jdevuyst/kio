package main

import api "kio/pkg-demo"

func verifyNamedGenericArms(pkg *api.Package) {
	type unit = api.KioIndexUnit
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
