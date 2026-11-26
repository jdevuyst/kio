package main
import ("fmt"; k "kio/pkg-realpack")
type vault struct { value k.Value }
type host struct { shared *vault; events []string }
func (h *host) NumberToKio(v int) int32 {h.events=append(h.events,"number-in");return int32(v+10)}
func (h *host) NumberFromKio(v int32) int {h.events=append(h.events,"number-out");return int(v)-10}
func (h *host) CountToKio(v int) int32 {h.events=append(h.events,"count-in");return int32(v+100)}
func (h *host) CountFromKio(v int32) int {h.events=append(h.events,"count-out");return int(v)-100}
func (*host) Observe(int) int {panic("unexpected observe")}
func (*host) Selection() {panic("unexpected selection")}
func (h *host) Argument() {h.events=append(h.events,"argument")}
func (h *host) Save(v k.Value) {h.events=append(h.events,"save");h.shared.value=v}
func (h *host) Load() k.Value {h.events=append(h.events,"load");return h.shared.value}
func (h *host) Store(v k.Value) k.Box[k.KioErasedIndex_S] {h.events=append(h.events,"store");return k.UnsafeBoxFromNative[k.KioErasedIndex_S](&vault{value:v})}
func (h *host) Extract(v k.Box[k.KioErasedIndex_S]) k.Value {h.events=append(h.events,"extract");return v.UnsafeNative().(*vault).value}
func main(){ shared:=&vault{};origin,receiver:=&host{shared:shared},&host{shared:shared};p,q:=k.New[int,int](origin),k.New[int,int](receiver)
 count:=0; native:=func(x int) int {count++;return x+1}; same:=q.Api.Identity(native);if count!=0||same(7)!=8||count!=1{panic("native identity")};receiver.events=nil
 p.Api.SaveIdentity[int]()
 if fmt.Sprint(origin.events)!="[save]" || len(receiver.events)!=0 {panic("save effects")}
 got:=q.Api.LoadAny[func(int)int]()
 if fmt.Sprint(receiver.events)!="[load]"||got(9)!=9 {panic("fresh identity")}
 fmt.Println("fresh generic callback pass",origin.events,receiver.events)
}
