package main

import (
	"fmt"

	k "kio/pkg-realpack"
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
var _ k.Prepared[k.IndexEnv_Old__ledger_ret]
var _ k.Prepared[k.IndexEnv_Old__archive_ret]
var _ k.Prepared[k.IndexEnv_Old__lookup_ret]
var _ k.Prepared[k.IndexExp_Old__find_ret]

func main() {
	_ = k.ChooseResultCase1Value{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.LedgerResult_{Phone: k.Unit{}, Title: k.Unit{}}
	_ = k.BoxedResult{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.ArchiveResult{Phone: k.Unit{}, Title: k.Unit{}}
	_ = k.LookupResult{Title: k.Unit{}, Phone: k.Unit{}}
	_ = k.TaggedResult_{Title: k.Unit{}, Phone: k.Unit{}}
	h := &host{}
	pkg := k.New(h)
	var _ k.Contact[k.Unit] = pkg.Old.Find()
	var _ k.TaggedResult = pkg.Old.FindTagged()
	var _ k.Choice = pkg.Old.ChooseContact()
	cell := k.UnsafeCellFromNative[k.Contact[k.Unit]]("stored")
	if pkg.Old.Boxed(cell).UnsafeNative() != "stored" || h.calls != 3 {
		panic(h.calls)
	}
	fmt.Println("ok")
}
