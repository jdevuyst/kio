# Input rows retain run-tests.sh's ten-field applicability relation. Append
# the baseline, selected environment, and whether its copied manifest changes.
function hash(text,    i, c, value) {
  value = 5381
  for (i = 1; i <= length(text); i++) {
    c = ord[substr(text, i, 1)]
    if (c == "") c = 1
    value = (value * 33 + c) % 2147483647
  }
  return value
}
function emit(row, baseline, environment, rewrite) {
  print row "\t" baseline "\t" environment "\t" rewrite
}
BEGIN { for (i = 32; i < 127; i++) ord[sprintf("%c", i)] = i }
FILENAME == table {
  if ($0 ~ /^#/ || $0 == "") next
  split($0, fields, / +/)
  backend = fields[1]
  index_ = ++count[backend]
  baselines[backend, index_] = fields[2]
  lower[backend, index_] = fields[3]
  upper[backend, index_] = fields[4]
  role[backend] = fields[5]
  next
}
FILENAME == probe {
  if ($4 == "missing") missing[$1, $2] = 1
  if ($4 == "ready" && $5 != "") {
    slot = ++choices[$1, $5]
    available[$1, $5, slot] = $2
  }
  next
}
FILENAME == policies { policy[$1] = $2; next }
{
  backend = $7
  # Kio' is a phase artifact, and preserved fixtures may deliberately have no
  # valid baseline. Their written selectors remain their own test subject.
  if (!(backend in count)) { emit($0, "phase-artifact", "none", 0); next }
  if (mode == "any" && policy[$3] != "current-only") {
    for (i = 1; i <= count[backend]; i++) {
      baseline = baselines[backend, i]
      if (!choices[backend, baseline]) {
        print "error: no compatible local tool for " backend "/" baseline | "cat >&2"
        exit 2
      }
    }
  }
  if (policy[$3] != "parametric" && policy[$3] != "current-only") {
    # Preserve the written selector and run once using the newest baseline.
    last = count[backend]
    source_env = upper[backend, last]
    if (mode == "any") {
      baseline = baselines[backend, last]
      source_env = available[backend, baseline, choices[backend, baseline]]
    }
    emit($0, "source-preserved", source_env, 0)
    next
  }
  name = substr($3, length(cases_dir) + 2)
  key = scope SUBSEP seed SUBSEP name SUBSEP backend
  for (index_ = 1; index_ <= count[backend]; index_++) {
    baseline = baselines[backend, index_]
    low = lower[backend, index_]
    high = upper[backend, index_]
    # JS embeds locked QuickJS. Only the separate Node witnesses use Node
    # as the host. Contributions always use the pinned upper environment.
    if (mode == "any" && policy[$3] != "current-only") {
      slot = 1 + hash(key SUBSEP baseline SUBSEP "environment") % choices[backend, baseline]
      emit($0, baseline, available[backend, baseline, slot], 1)
    } else if (policy[$3] == "current-only" || role[backend] == "locked-quickjs" || low == high) {
      emit($0, baseline, high, 1)
    } else if (mode == "sample") {
      draw = hash(key SUBSEP baseline SUBSEP "environment") % 2
      if ((backend, low) in missing) draw = 1
      if ((backend, high) in missing) draw = 0
      emit($0, baseline, (draw == 0 ? low : high), 1)
    } else {
      if (mode != "upper") emit($0, baseline, low, 1)
      if (mode != "lower") emit($0, baseline, high, 1)
    }
  }
}
