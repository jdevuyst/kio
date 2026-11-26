import missing_host_selector


def supplied():
    return {
        "api": {"plain": lambda: None, "do_work": lambda: None},
        "data_api": {"_do_work_": lambda: None},
        "nested": {"leaf": {"nested_work": lambda: None}},
    }


for namespace, selector in (
    ("api", "plain"),
    ("api", "do_work"),
    ("data_api", "_do_work_"),
    ("nested.leaf", "nested_work"),
):
    host = supplied()
    owner = host
    for part in namespace.split("."):
        owner = owner[part]
    del owner[selector]
    expected = f"missing host item: {namespace}.{selector}"
    try:
        missing_host_selector.create_missing_host_selector(host)
    except RuntimeError as error:
        assert str(error) == expected, (str(error), expected)
    else:
        raise AssertionError(f"missing {namespace}.{selector} was accepted")

missing_host_selector.create_missing_host_selector(supplied())
