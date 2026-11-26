package main
import ("testing"; "fmt"; k "kio/pkg-realpack")
func hostBoundary(helper bool) (*k.Package[int,int], *host) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 value:=k.Product[int,int]{F0:5,F1:7}
 if helper { shared.value=q.Api.LoadClosedBothResultView().Prepare(value).Erase(); if len(receiver.events)!=0 {panic("preparation ran adapter")} } else { p.Api.SaveAny(value) }
 return q,receiver
}
func TestIgnoredBoundary(t *testing.T) {
 for _,helper:=range []bool{false,true} {q,h:=hostBoundary(helper);q.Api.LoadClosedIgnored();if got:=fmt.Sprint(h.events);got!="[load number-in number-in argument]" {t.Fatalf("helper=%v effects=%s",helper,got)}}
}
func TestAfterEffectBoundary(t *testing.T) {
 for _,helper:=range []bool{false,true} {q,h:=hostBoundary(helper);if got:=q.Api.LoadClosedAfterEffect();got!=5 {t.Fatalf("value %d",got)};if got:=fmt.Sprint(h.events);got!="[load number-in number-in argument number-out]" {t.Fatalf("helper=%v effects=%s",helper,got)}}
}
func TestForwardBoundary(t *testing.T) {
 for _,helper:=range []bool{false,true} {q,h:=hostBoundary(helper);q.Api.LoadClosedForward();if got:=fmt.Sprint(h.events);got!="[load number-in number-in save]" {t.Fatalf("helper=%v effects=%s",helper,got)}}
}
func TestAbstractForwardBoundary(t *testing.T) {
 q,h:=hostBoundary(false);q.Api.ForwardAbstract[k.Product[int,int]]()
 if got:=fmt.Sprint(h.events);got!="[load argument save]" {t.Fatalf("abstract %s",got)}
}
func TestClosedProduct(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveClosedPair(5,7);if fmt.Sprint(origin.events)!="[number-in number-in save]" {t.Fatalf("save %v",origin.events)}
 if got:=q.Api.LoadClosedFirst();got!=5 || fmt.Sprint(receiver.events)!="[load number-out]" {t.Fatalf("load got=%d events=%v",got,receiver.events)}
}
func TestClosedProductRepeated(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveAny(k.Product[int,int]{F0:5,F1:7})
 got:=q.Api.LoadClosedBoth()
 if got.F0!=5 || got.F1!=7 || fmt.Sprint(receiver.events)!="[load number-in number-in number-out number-out]" {t.Fatalf("product=%v effects=%v",got,receiver.events)}
}
func TestClosedProductSameValueReused(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveAny(k.Product[int,int]{F0:5,F1:7})
 got:=q.Api.LoadClosedReuse()
 if got.F0!=5 || got.F1!=7 || fmt.Sprint(receiver.events)!="[load number-in number-in number-out observe count-in argument number-out observe count-in number-out number-out]" {t.Fatalf("product=%v effects=%v",got,receiver.events)}
}
func TestClosedProductDistinctReturns(t *testing.T) {
 shared:=&vault{};origin,first,second:=&host{shared:shared},&host{shared:shared},&host{shared:shared};p,q,r:=k.New[int,int](origin),k.New[int,int](first),k.New[int,int](second)
 p.Api.SaveAny(k.Product[int,int]{F0:5,F1:7})
 a:=q.Api.LoadClosedBoth();b:=r.Api.LoadClosedBoth()
 if a.F0!=5 || b.F1!=7 || fmt.Sprint(first.events)!="[load number-in number-in number-out number-out]" || fmt.Sprint(second.events)!="[load number-in number-in number-out number-out]" {t.Fatalf("values=%v,%v first=%v second=%v",a,b,first.events,second.events)}
}
