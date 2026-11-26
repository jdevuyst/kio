package main
import ("testing"; "fmt"; k "kio/pkg-realpack")
type namedCallback func(int) int
func TestSaved(t *testing.T) { main() }
func TestOpaqueBox(t *testing.T) {
 origin,receiver:=&host{},&host{};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 box:=p.Api.BoxIdentity[int]()
 if fmt.Sprint(origin.events)!="[store]" { t.Fatalf("store: %v",origin.events) }
 got:=q.Api.UnpackAny(box)
 if fmt.Sprint(receiver.events)!="[extract]" || got(7)!=7 {t.Fatalf("extract: %v",receiver.events)}
}
func TestDirectRoles(t *testing.T) {
 h:=&host{};q:=k.New[int,int](h)
 if q.Api.NumberIdentity()(7)!=7 || fmt.Sprint(h.events)!="[number-in number-out]" {t.Fatalf("number: %v",h.events)}
 h.events=nil
 if q.Api.CountIdentity()(7)!=7 || fmt.Sprint(h.events)!="[count-in count-out]" {t.Fatalf("count: %v",h.events)}
}
func TestConcreteNumber(t *testing.T) {
 shared:=&vault{}; origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveNumberIdentity(); got:=q.Api.LoadNumberIdentity()
 if fmt.Sprint(receiver.events)!="[load]" {t.Fatalf("load: %v",receiver.events)}
 if got(7)!=7 || fmt.Sprint(receiver.events)!="[load number-in number-out]" {t.Fatalf("call: %v",receiver.events)}
}
func TestConcreteCount(t *testing.T) {
 shared:=&vault{}; origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveCountIdentity(); got:=q.Api.LoadCountIdentity()
 if fmt.Sprint(receiver.events)!="[load]" {t.Fatalf("load: %v",receiver.events)}
 if got(7)!=7 || fmt.Sprint(receiver.events)!="[load count-in count-out]" {t.Fatalf("call: %v",receiver.events)}
}
func TestNativeUnchanged(t *testing.T) {
 h:=&host{}; p:=k.New[int,int](h); calls:=0
 var f namedCallback = func(x int) int {calls++;return x+1}
 got:=p.Api.Identity(f)
 if calls!=0 {t.Fatal("eager call")}; var same namedCallback=got
 if same(4)!=5 || calls!=1 || len(h.events)!=0 {t.Fatalf("native %v %d",h.events,calls)}
}
func TestOriginCapture(t *testing.T) {
 v:=&vault{};origin,receiver:=&host{shared:v},&host{shared:v};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 p.Api.SaveEffectIdentity[int]()
 if fmt.Sprint(origin.events)!="[save]" {t.Fatalf("eager: %v",origin.events)}
 f:=q.Api.LoadAny[func(int)int]()
 if fmt.Sprint(receiver.events)!="[load]" || fmt.Sprint(origin.events)!="[save]" {t.Fatalf("recovery: %v %v",origin.events,receiver.events)}
 if f(8)!=8 || fmt.Sprint(origin.events)!="[save argument]" || fmt.Sprint(receiver.events)!="[load]" {t.Fatalf("capture: %v %v",origin.events,receiver.events)}
}
