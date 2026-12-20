#!/bin/sh
# SUBJECT: Go documentation names explicitly written product and sum types at each callable slot.
# CONTRACT: specs/backends/go.md § Stable boundary aliases.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd out/go
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
mkdir -p "$scratch/gotmp" "$scratch/telemetry"
export GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry"
go doc -all . >"$scratch/doc"
python3 - "$scratch/doc" <<'PY'
from pathlib import Path
import re
import sys
doc = Path(sys.argv[1]).read_text()
for signature in (
    'EchoChoice(value Choice[Text]) Choice[Text]',
    'EchoRecord(value Record[Text]) Record[Text]',
    'Lookup(value Record[Text]) Choice[Text]',
    'Boxed(value Box[Record[Text]]) Box[Record[Text]]',
    'Envelope(value Envelope[Text]) Envelope[Text]',
    'Generic[A any](value Pair[Text, A]) Pair[Text, A]',
    'Anonymous(value AnonymousValue[Text]) AnonymousResult[Text]',
):
    assert signature in doc, signature
# A contextual callback type must show the written domain and result.
callback = 'func(Record[Text]) Choice[Text]'
if f'Callback(value {callback})' not in doc:
    signature = re.search(r'\bCallback\(value (\w+)\[Text\]\)', doc)
    assert signature, 'Callback'
    assert f'type {signature[1]}[Text any] = {callback}' in doc
# Index aliases identify the exact Kio type even when the public value
# already has a written name. Only the value aliases would be redundant.
values = [name for name in re.findall(r'(?m)^type (\w+)', doc) if not name.endswith('Index')]
values.extend(re.findall(r'(?m)^func New(\w+)', doc))
for prefix in ('EchoChoiceValue', 'EchoChoiceResult', 'EchoRecordValue', 'EchoRecordResult', 'LookupValue', 'LookupResult', 'EnvelopeValue', 'EnvelopeResult', 'BoxedValue', 'BoxedResult', 'CallbackValueCallbackArg0', 'CallbackValueCallbackResult'):
    assert not any(name.startswith(prefix) for name in values), prefix
for name in ('NewChoiceRecord', 'NewAnonymousValueRecord', 'NewAnonymousResultRecord'):
    assert 'func '+name+'[' in doc, name
PY
