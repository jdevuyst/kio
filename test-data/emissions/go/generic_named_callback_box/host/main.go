package main

import (
	"fmt"

	k "kio/pkg-realpack"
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
	callback := q.Api.UnpackAny(p.Api.BoxNamed[int, string]())
	if fmt.Sprint(origin.events) != "[store]" || fmt.Sprint(receiver.events) != "[extract]" {
		panic("eager callback effects")
	}
	if callback(k.Product[int, string]{F0: 4, F1: "ok"}) != "ok" {
		panic("callback product argument")
	}
	if fmt.Sprint(origin.events) != "[store touch]" || fmt.Sprint(receiver.events) != "[extract]" {
		panic("callback capture")
	}
	fmt.Println("ok")
}
