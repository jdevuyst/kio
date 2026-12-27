package client

import (
	"terminal"
	"testing"
)

type host struct{ calls int }

func (h *host) Stop() terminal.Value {
	h.calls++
	panic(h)
}

func TestStop(t *testing.T) {
	h := new(host)
	api := terminal.New(h).Api
	defer func() {
		if caught := recover(); caught != h || h.calls != 1 {
			t.Fatalf("wanted the host panic after one call, got %v after %d", caught, h.calls)
		}
	}()
	api.StopNow()
}
