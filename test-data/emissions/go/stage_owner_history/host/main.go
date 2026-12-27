package main

import (
	"fmt"

	k "stage_store"
)

func main() {
	pkg := k.New[string](nil)
	var _ k.SelectIdentity_
	apply := func(stage k.ExposeResult[string]) string {
		selected := k.SelectIdentity[k.AtomIndex[string]](stage)
		return k.NativeAtom[string](selected(k.PrepareAtom("kept")).Erase())
	}
	if apply(pkg.Api.Expose()) != "kept" || apply(pkg.Api.ExposeAgain()) != "kept" {
		panic("selected Kio stage changed its argument")
	}
	opened := 0
	native := k.NewIdentityStage[string](nil, func() func(k.Value) k.Value {
		opened++
		return func(value k.Value) k.Value { return value }
	})
	if opened != 0 {
		panic("constructing a native stage selected it")
	}
	if apply(native) != "kept" || opened != 1 {
		panic("native stage selection did not execute exactly once")
	}
	var input k.RelayFirst[string] = k.NewRelayFirstStage[string](nil, func() func(k.Value) k.Value {
		return func(value k.Value) k.Value { return value }
	})
	view := pkg.Api.RelayFirstView()
	var prepared k.Prepared[k.RelayFirstIndex[string]] = view.Prepare(input)
	stage := pkg.Api.Relay(view.Unprepare(prepared))
	selected := k.SelectRelayFirst[k.AtomIndex[string]](stage)
	if k.NativeAtom[string](selected(k.PrepareAtom("renamed")).Erase()) != "renamed" {
		panic("renamed parameter changed the stage")
	}
	var _ k.Unit = pkg.Api.RelayFirstView_()
	fmt.Println("shared stage names and history ok")
}
