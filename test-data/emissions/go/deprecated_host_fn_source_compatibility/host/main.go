package main

import app "retained_host/app"

type host struct{}

func (host) Open() string { return "live" }

func (host) StrToKio(value string) string { return value }

func (host) StrFromKio(value string) string { return value }

// oldHost is the unchanged pre-removal structural host: its extra methods use
// the frozen source aliases, while the current Host interface requires only
// the live method and adapters embedded from host.
type oldHost struct{ host }

func (oldHost) Log(value string) { panic("removed log method dispatched") }

func (oldHost) Archived(
	head string,
	value app.ArchivedValue[string],
) app.ArchivedResult[string] {
	panic("removed archived method dispatched")
}

func main() {
	pkg := app.New[string](host{})
	if pkg.Api.Echo("live") != "live" {
		panic("live export returned the wrong value")
	}
	oldPkg := app.New[string](oldHost{})
	if oldPkg.Api.Echo("old host") != "old host" {
		panic("live export returned the wrong value for the unchanged host")
	}

	var head string = "head"
	var input app.ArchivedValue[string] = app.NewArchivedValueCase1[string]("left")
	var nested app.ArchivedResultCase1Value[string] = app.NewArchivedResultCase1ValueCase2[string]("right")
	var output app.ArchivedResult[string] = app.NewArchivedResultCase1[string](nested)
	_, _, _ = head, input, output
}
