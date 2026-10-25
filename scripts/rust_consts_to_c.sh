#!/usr/bin/env sh
# Prints a C static assertion for each plain numeric `const NAME: type = value;` in a Rust file, so the C declaration
# checks compare every constant the Rust file declares with the system header's. Names in $2 (space-separated) are the
# file's own, not the header's, and are left out; any other name the header lacks fails to compile.
# Usage: rust_consts_to_c.sh file.rs "OWN_NAME OTHER_NAME"
sed -n 's/^\(pub(crate) \)\{0,1\}const \([A-Z][A-Z0-9_]*\): [iu][0-9a-z]* = \(0x[0-9a-fA-F_]*\|[0-9_]*\);.*/\2 \3/p' "$1" |
while read -r name value; do
  case " $2 " in *" $name "*) continue ;; esac
  v=$(printf '%s' "$value" | tr -d _)
  printf '#ifndef %s\n#error "%s (from %s) is not in the header"\n#endif\n' "$name" "$name" "$1"
  printf '_Static_assert((%s) == (%s), "%s differs from %s");\n' "$name" "$v" "$name" "$1"
done
