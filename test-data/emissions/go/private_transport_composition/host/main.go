package main
import k "kio/pkg-realpack"
type vault struct { value k.Value; seed k.Value }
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


func (h *host) SaveSeed(v k.Value) {h.events=append(h.events,"seed-save");h.shared.seed=v}
func (h *host) LoadSeed() k.Value {h.events=append(h.events,"seed-load");return h.shared.seed}
