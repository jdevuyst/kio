package main

import (
	"fmt"

	k "realpack"
)

type host struct{ calls int }

func (h *host) Lookup() k.Contact[k.Unit] {
	h.calls++
	return k.Contact[k.Unit]{Name: k.Unit{}, F1: k.Unit{}}
}

func (h *host) Choose() k.Choice {
	h.calls++
	return k.NewChoiceRecord(k.Record{Name: k.Unit{}, F1: k.Unit{}})
}

func (h *host) Tagged() k.TaggedResult {
	h.calls++
	return k.TaggedResult{Name: k.Unit{}, Email: k.Unit{}}
}

var _ = k.LedgerResult{Name: k.Unit{}, F1: k.UnsafeCellFromNative[k.Unit]("ledger")}
var _ k.Prepared[k.SendToNotifyIndex]
var _ = k.SendToNotify_{Phone: k.Unit{}, Title: k.Unit{}}
var _ = k.SendToNotifyIndex_{Phone: k.Unit{}, Title: k.Unit{}}
var _ k.Prepared[k.CellIndex]
var _ = k.CellIndex_{Phone: k.Unit{}, Title: k.Unit{}}
var _ k.Prepared[k.LedgerResultIndex]
var _ = k.LedgerResultIndex_{Phone: k.Unit{}, Title: k.Unit{}}
var _ k.Prepared[k.ArchiveResultIndex]
var _ k.Prepared[k.LookupResultIndex]
var _ k.Prepared[k.FindResultIndex]

func main() {
	_ = k.ChooseResultCase1Value{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.LedgerResult_{Phone: k.Unit{}, Title: k.Unit{}}
	_ = k.BoxedResult{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.ArchiveResult{Phone: k.Unit{}, Title: k.Unit{}}
	_ = k.LookupResult{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.TaggedResult_{Title: k.Unit{}, Phone: k.Unit{}}
	h := &host{}
	pkg := k.New(h)
	var notify k.SendToNotify = func(label k.Contact[k.Unit]) k.Contact[k.Unit] { return label }
	var _ k.Contact[k.Unit] = pkg.Old.SendTo(pkg.Old.Find(), notify)
	var _ k.TaggedResult = pkg.Old.FindTagged()
	var _ k.Choice = pkg.Old.ChooseContact()
	cell := k.UnsafeCellFromNative[k.Contact[k.Unit]]("stored")
	if pkg.Old.Boxed(cell).UnsafeNative() != "stored" || h.calls != 3 {
		panic(h.calls)
	}
	fmt.Println("ok")
}
