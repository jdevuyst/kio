package main
import ("testing"; "fmt"; k "kio/pkg-realpack")
func TestProductOfFreshArrows(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int](origin),k.New[int](receiver)
 p.Api.SaveArrowPair[int]()
 if fmt.Sprint(origin.events)!="[save]" {t.Fatalf("eager %v",origin.events)}
 pair:=q.Api.LoadAny[k.Product[func(int)int,func(int)int]]()
 if fmt.Sprint(receiver.events)!="[load]" || pair.F0(7)!=7 || pair.F1(9)!=9 {t.Fatalf("values %v",receiver.events)}
}
func TestProductArrowBody(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int](origin),k.New[int](receiver)
 p.Api.SaveNumberArrowPair()
 if got:=q.Api.RunNumberArrowPair(7);got!=7 || fmt.Sprint(receiver.events)!="[number-in load number-out]" {t.Fatalf("result=%d events=%v",got,receiver.events)}
}
func TestFreshArrowReturnsProduct(t *testing.T) {
 shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int](origin),k.New[int](receiver)
 p.Api.SetupPairSeed(5,7)
 if fmt.Sprint(origin.events)!="[seed-save save]" {t.Fatalf("eager %v",origin.events)}
 f:=q.Api.LoadAny[func()k.Product[int,int]]()
 if fmt.Sprint(receiver.events)!="[load]" {t.Fatalf("recovery %v",receiver.events)}
 v:=f();if v.F0!=5 || v.F1!=7 || fmt.Sprint(origin.events)!="[seed-save save seed-load]" {t.Fatalf("result %v origin %v",v,origin.events)}
}
