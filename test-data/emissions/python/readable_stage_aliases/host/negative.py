from callback_probe import Identity, KioFn

def wrong(callback: Identity) -> int:
    selected: KioFn[int, int] = callback.advance()
    selected(1)
    return selected("wrong")
