package main

import (
	artifact "driver/artifact"
	"fmt"
	"reflect"
)

type vault struct{ value artifact.Value }
type host struct {
	name          string
	number, count int
	events        *[]string
}

func (h host) event(name string) { *h.events = append(*h.events, h.name+name) }
func (h host) NumberToKio()      { h.event("ordinary NumberToKio") }
func (h host) ApiNumberToKio(value int) int32 {
	h.event("NumberIn")
	return int32(value + h.number)
}
func (h host) NumberFromKio(value int32) int {
	h.event("NumberOut")
	return int(value) - h.number
}
func (h host) CountToKio(value int) int32   { h.event("CountIn"); return int32(value + h.count) }
func (h host) CountFromKio(value int32) int { h.event("CountOut"); return int(value) - h.count }
func (h host) Store(value artifact.Value) artifact.Box[artifact.KioErasedIndex_S] {
	return artifact.UnsafeBoxFromNative[artifact.KioErasedIndex_S](&vault{value})
}
func (h host) Extract(value artifact.Box[artifact.KioErasedIndex_S]) artifact.Value {
	h.event("extract")
	return value.UnsafeNative().(*vault).value
}
func (h host) Inspect(value int) int { h.event("inspect"); return value + 3 }
func (h host) Created()              { h.event("created") }
func (h host) Tick()                 { h.event("tick") }

func checkEvents(events *[]string, expected ...string) {
	if !reflect.DeepEqual(*events, expected) {
		panic(fmt.Sprintf("events: %v; wanted %v", *events, expected))
	}
	*events = nil
}

func mustPanic(call func()) {
	defer func() {
		if recover() == nil {
			panic("private representation became a structural view")
		}
	}()
	call()
}

func main() {
	var events []string
	sameNative := artifact.New[int, int, any](host{name: "same.", events: &events})
	if got := sameNative.Api.UnboxCount(sameNative.Api.BoxNumber(19)); got != 19 {
		panic(fmt.Sprintf("unboxed %d, want 19", got))
	}
	checkEvents(&events, "same.NumberIn", "same.extract", "same.CountOut")
	sameNative.Api.CallPreferredHook()
	checkEvents(&events, "same.ordinary NumberToKio")

	first := artifact.New[int, int, any](host{"first.", 100, 1000, &events})
	second := artifact.New[int, int, any](host{"second.", 200, 2000, &events})
	callback := func(value int) int { events = append(events, "callback"); return value + 7 }
	first.Api.UseCallbackValueCallbackView()
	prepared := first.Api.UseCallbackValueCallbackView_().Prepare(callback)
	checkEvents(&events)
	box := artifact.UnsafeBoxFromNative[func(int) int](&vault{prepared.Erase()})
	if second.Api.UseCallback(box, 11) != 21 {
		panic("receiver role conversion changed callback result")
	}
	checkEvents(&events, "second.NumberIn", "second.extract", "second.NumberOut", "callback", "second.CountIn", "second.CountOut", "second.inspect", "second.CountIn", "second.CountOut")

	// Both callbacks use the same native Box type. The checked signature
	// selects Count on input and Number on output for this operation.
	typedReverse := first.Api.UseReversedValueCallbackView().Prepare(callback)
	reversed := artifact.UnsafeBoxFromNative[func(int) int](&vault{typedReverse.Erase()})
	if second.Api.UseReversed(reversed, 23) != 30 {
		panic("receiver reversed role conversion changed callback result")
	}
	checkEvents(&events, "second.CountIn", "second.extract", "second.CountOut", "callback", "second.NumberIn", "second.NumberOut")

	// Generic identity preserves the ordinary native callback and its capture.
	native := second.Api.Relay(callback)
	checkEvents(&events)
	if native(11) != 18 {
		panic("generic identity changed the native callback")
	}
	checkEvents(&events, "callback")

	pair := artifact.Product[int, int]{F0: 13, F1: 17}
	canonical := second.Api.Relay(pair)
	got := first.Api.Relay(canonical)
	checkEvents(&events)
	if got.F0 != 13 || got.F1 != 17 {
		panic("generic identity changed the native pair")
	}

	kioBox := second.Api.OwnCallback()
	checkEvents(&events)
	kioCallback := first.Api.UseCallbackValueCallbackView_().Native(kioBox.UnsafeNative().(*vault).value)
	if kioCallback(1) != -993 {
		panic("Kio-created Count was inferred from native int")
	}
	checkEvents(&events, "first.NumberIn", "first.CountOut")

	var secret artifact.Secret = first.Api.MakeSecret(23, 29)
	checkEvents(&events, "first.NumberIn", "first.CountIn")
	outer := first.Api.Outer.Mk(secret)
	secret = first.Api.Outer.Get(outer)
	secret = first.Api.ThroughOuter(outer)
	secret = first.Forward.Unwrap(outer)
	secret = first.Api.Field(artifact.FieldArg0{SecretSlot: first.Api.Labelled(secret), F1: artifact.Unit{}})
	secret = first.Api.OpenPacked(first.Api.MakePacked(secret))
	secretValue := first.Api.Relay(first.Api.Secret.View().Prepare(secret))
	checkEvents(&events)
	mustPanic(func() { _ = first.Api.PairResultView().Native(secretValue.Erase()) })
	mustPanic(func() { _ = artifact.NativeAtom[any](secretValue.Erase()) })
	read := first.Api.ReadSecret(first.Api.Secret.View().Unprepare(secretValue))
	if read.F0 != 23 || read.F1 != 29 {
		panic("opaque nominal identity changed")
	}
	checkEvents(&events, "first.NumberOut", "first.CountOut")

	var nilInterface any
	var nilPointer *int
	if artifact.NativeAtom[any](first.Api.Relay(artifact.PrepareAtom(nilInterface)).Erase()) != nil {
		panic("nil interface atom")
	}
	if artifact.NativeAtom[*int](first.Api.Relay(artifact.PrepareAtom(nilPointer)).Erase()) != nil {
		panic("typed nil atom")
	}
	if first.Api.EchoToken(nil) != nil {
		panic("nil native interface")
	}
	mustPanic(func() { _ = artifact.NativeAtom[any](artifact.UnitView().Prepare(artifact.Unit{}).Erase()) })
	type embedded struct{ artifact.Product[int, int] }
	atom := embedded{artifact.Product[int, int]{F0: 31, F1: 37}}
	if artifact.NativeAtom[embedded](first.Api.Relay(artifact.PrepareAtom(atom)).Erase()) != atom {
		panic("host atom was structurally unwrapped")
	}
	function := func() int { return 41 }
	if artifact.NativeAtom[func() int](first.Api.Relay(artifact.PrepareAtom(function)).Erase())() != 41 {
		panic("host callable atom")
	}
	boxed := first.Api.RelayBox[artifact.Index_api__Box, func(int) int](first.Api.UseCallbackValueView().Prepare(box).Erase())
	if first.Api.UseCallbackValueView().Native(boxed).UnsafeNative() != box.UnsafeNative() {
		panic("abstract constructor transport inspected storage")
	}
	checkEvents(&events)
	stage := first.Api.Stage()
	checkEvents(&events, "first.created")
	first.Api.Ignore(first.Api.StageResultView().Prepare(stage))
	checkEvents(&events)
	stage.Invoke()
	stage.Invoke()
	checkEvents(&events, "first.tick", "first.tick")
	fmt.Println("canonical value views ok")
}
