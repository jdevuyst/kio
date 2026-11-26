package main
import (
	"testing"

	k "kio/pkg-realpack"
)
func TestLocal(t *testing.T) { local() }
func TestNested(t *testing.T) { nested() }
func TestInter(t *testing.T) { inter() }
func TestPartial(t *testing.T) { partial() }


func TestUnitViewRecoversStoredGenericValue(t *testing.T) {
	h := &host{}
	box := k.New[int, int](h).Api.BoxUnit()
	value := box.UnsafeNative().(*vault).value
	if len(h.events) != 1 || h.events[0] != "store" {
		t.Fatalf("storing the value produced unexpected effects: %v", h.events)
	}
	if k.UnitView().Native(value) != (k.Unit{}) {
		t.Fatal("erased Unit must recover through its exact view")
	}
}
