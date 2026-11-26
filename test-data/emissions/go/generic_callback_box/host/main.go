package main

import (
	"fmt"
	k "kio/pkg-realpack"
	"reflect"
)

type vault struct{ value k.Value }
type host struct{ events []string }

func (h *host) Store(v k.Value) k.Box[k.KioErasedIndex_S] {
	h.events = append(h.events, "store")
	return k.UnsafeBoxFromNative[k.KioErasedIndex_S](&vault{value: v})
}
func (h *host) Extract(b k.Box[k.KioErasedIndex_S]) k.Value {
	h.events = append(h.events, "extract")
	return b.UnsafeNative().(*vault).value
}
func (h *host) Touch() { h.events = append(h.events, "touch") }
func main() {
	origin, receiver := &host{}, &host{}
	p, q := k.New(origin), k.New(receiver)
	saved := p.Api.BoxConst[int, string]("ok")
	if fmt.Sprint(origin.events) != "[store]" {
		panic("eager origin effects")
	}
	f := q.Api.UnpackAny[func(int) string](saved)
	if fmt.Sprint(receiver.events) != "[extract]" {
		panic("extract effects")
	}
	if got := f(7); got != "ok" {
		panic("captured value")
	}
	if fmt.Sprint(origin.events) != "[store touch]" || fmt.Sprint(receiver.events) != "[extract]" {
		panic("callback capture")
	}
	calls := 0
	native := func(x int) int { calls++; return x + 1 }
	same := q.Api.Identity(native)
	if calls != 0 || same(1) != 2 || calls != 1 {
		panic("native callback")
	}
	origin.events, receiver.events = nil, nil
	relayed := q.Api.UnpackAny(p.Api.BoxRelay[int, string]("relayed"))
	if fmt.Sprint(origin.events) != "[store]" || fmt.Sprint(receiver.events) != "[extract]" {
		panic("eager relay effects")
	}
	if relayed(8) != "relayed" || fmt.Sprint(origin.events) != "[store touch]" {
		panic("relayed callback capture")
	}
	origin.events, receiver.events = nil, nil
	recovered := q.Api.UnpackAny(p.Api.BoxNative(native))
	if calls != 1 || reflect.ValueOf(recovered).Pointer() != reflect.ValueOf(native).Pointer() {
		panic("native callback transport")
	}
	if recovered(2) != 3 || calls != 2 || fmt.Sprint(origin.events) != "[store]" ||
		fmt.Sprint(receiver.events) != "[extract]" {
		panic("native callback execution")
	}
	fmt.Println("ok")
}
