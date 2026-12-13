# Join the two catalogs once for setup, discovery and execution. No interpreter
# from the target toolchains is required to bootstrap the installer.
function fail(why) {
  print "error: " why " in " FILENAME " at row " FNR | "cat >&2"
  failed = 1
  exit 2
}
function id(word) { return word ~ /^[a-zA-Z0-9][a-zA-Z0-9_-]*$/ }
function version(word) { return word ~ /^[0-9]+([.][0-9]+)*$/ }
function reversed(lo, hi,    a,b,n,i) {
  split(lo, a, /[.]/)
  n = split(hi, b, /[.]/)
  for (i = 1; i <= n; i++)
    if (a[i]+0 != b[i]+0) return a[i]+0 > b[i]+0
  return 0
}
/^#/ || NF == 0 { next }
FILENAME == implementations {
  if (NF != 3 || !id($1) || !id($2) || !id($3) || $1 in latest)
    fail("invalid or duplicate implementation")
  latest[$1] = $2
  role[$1] = $3
  next
}
{
  if (NF != 6 || !($1 in latest) || !id($2) || !version($3) || !id($5) ||
      seen[$1,$2]++ || $2 == "latest") fail("invalid or duplicate baseline")
  if ($4 == "-" ? $6 != "-" : (!version($4) || !id($6) || reversed($3, $4)))
    fail("invalid ceiling or missing ceiling environment")
  mapped[$1] = 1
  print $1, $2, $5, ($4 == "-" ? latest[$1] : $6), role[$1], $3, $4
}
END {
  if (!failed) for (target in latest)
    if (!(target in mapped)) fail("no baseline for " target)
}
