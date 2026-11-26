import source_history
from source_history import LookupResult_, create_source_history

assert not hasattr(source_history, "KioNewtype_later__LookupResult")
assert not hasattr(source_history, "KioNewtype_M1_C5_laterN12_LookupResult")
package = create_source_history()
value: LookupResult_ = package.later.LookupResult.mk()
assert type(value) is LookupResult_
package.later.LookupResult.get(value)
print("surviving type import ok")
