package main

import k "kio/pkg-realpack"

type host struct { value k.Value; events []string }
func (h *host) NumberToKio(v int) int32 { h.events = append(h.events, "number-in"); return int32(v) }
func (h *host) NumberFromKio(v int32) int { h.events = append(h.events, "number-out"); return int(v) }
func (h *host) CountToKio(v int) int32 { h.events = append(h.events, "count-in"); return int32(v) }
func (h *host) CountFromKio(v int32) int { h.events = append(h.events, "count-out"); return int(v) }
func (h *host) Save(v k.Value) { h.events = append(h.events, "save"); h.value = v }
func (h *host) Load() k.Value { h.events = append(h.events, "load"); return h.value }
