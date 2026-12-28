# Temporary probe for #3056; removed before review.
probe() { printf '%s\n' "$1" | grep -E 'Finished|finished in|Running' | sed "s/^/trace ${0##*/} cargo: /" >&2 || true; }
spy() { # spy <command>...: print each program that ran 1 s or more
  strace -f -ttt -s 120 -e trace=execve -o "$SCRATCH/strace" "$@" >/dev/null 2>&1 || true
  awk -v n="${0##*/}" '$3 ~ /^execve\(/ && !($1 in s) && / = 0$/ {s[$1]=$2; c[$1]=substr($0, index($0,$3), 150)} /\+\+\+ (exited|killed)/ && ($1 in s) { if ($2-s[$1] >= 1) printf "trace %s spy: %.1f s at %.1f %s\n", n, $2-s[$1], s[$1]-t0, c[$1] } NR==1 {t0=$2}' "$SCRATCH/strace" >&2
}
