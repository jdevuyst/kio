from keyword_callables import KeywordCallablesHost, create


def increment(value: int) -> int:
    return value + 1


def check(host: KeywordCallablesHost) -> None:
    api = create(host).api
    wrong_result: int = api.return_("word")
    api.return__(1)
    api.return___(increment)("word")
    _ = wrong_result
