package main

import (
	"fmt"

	"kio/pkg-access"
)

type host struct{}

func (host) TextToKio(value string) string   { return value }
func (host) TextFromKio(value string) string { return value }

func deliver(records access.Records[string], tickets access.TicketOperations[string], receipts access.ReceiptOperations[string]) string {
	return receipts.Get(records.Deliver(tickets.Mk("sealed")))
}

func main() {
	pkg := access.New[string](host{})
	var first access.Clash[string] = pkg.Clash
	var _ access.Clash_ = pkg.Records.Clash.Mk()
	var _ access.Late = pkg.Records.Late.Mk()
	var later access.Late_[string] = pkg.Late
	var competitor access.TicketOperations_[string] = pkg.TicketOperations
	later.Ping()
	competitor.Ping()
	var exact access.Prepared[access.Index_records__Ticket] = pkg.Records.Ticket.View().Prepare(pkg.Records.Ticket.Mk("index"))
	if first.Identity(deliver(pkg.Records, pkg.Records.Ticket, pkg.Records.Receipt)) != "sealed" || pkg.Records.Receipt.Get(pkg.Records.Deliver(pkg.Records.Ticket.View().Unprepare(exact))) != "index" {
		panic("receiver lost its package or index")
	}
	fmt.Println("public receivers and exact indices verified")
}
