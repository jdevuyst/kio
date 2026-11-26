package main

import (
	"fmt"

	k "kio/pkg-realpack"
)

type host struct{ log string }

func (h *host) Print()      { h.log += "printer " }
func (h *host) AuditPrint() { h.log += "audit " }

func main() {
	h := &host{}
	k.New(h).Main.Run()
	if h.log != "printer audit printer audit " {
		panic(h.log)
	}
	fmt.Println("ok")
}
