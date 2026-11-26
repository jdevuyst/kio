package main

import k "kio/pkg-realpack"

type host struct { events []string }
func (h *host) NumberToKio(v int) int32 { h.events = append(h.events, "number-in"); return int32(v) }
func (h *host) NumberFromKio(v int32) int { h.events = append(h.events, "number-out"); return int(v) }
func (h *host) TextToKio(v string) string { h.events = append(h.events, "text-in"); return v }
func (h *host) TextFromKio(v string) string { h.events = append(h.events, "text-out"); return v }
func (h *host) Use(_ k.Value) { h.events = append(h.events, "use") }
