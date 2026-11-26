package main

import (
	"fmt"

	k "kio/pkg-realpack"
)

type host struct{ calls int }

func (h *host) Lookup() k.LookupResult {
	h.calls++
	return k.LookupResult{Name: k.Unit{}, Email: k.Unit{}}
}

func main() {
	_ = k.LookupResult_{Title: k.Unit{}, Phone: k.Unit{}}
	h := &host{}
	var _ k.LookupResult = k.New(h).Old.Find()
	if h.calls != 1 {
		panic(h.calls)
	}
	fmt.Println("ok")
}
