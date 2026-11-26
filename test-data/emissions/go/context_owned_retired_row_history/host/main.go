package main

import (
	"fmt"
	k "kio/pkg-realpack"
)

func main() {
	if k.New[int64](nil).Api.KeepClock(17) != 17 {
		panic("live clock round trip")
	}
	_ = k.LookupResult{Name: k.Unit{}, Email: k.Unit{}}
	_ = k.LookupResult_{Title: k.Unit{}, Phone: k.Unit{}}
	fmt.Println("ok")
}
