#!/usr/bin/env bash
# RUSTC_WRAPPER of build.sh. Cargo derives `-C metadata` of a crate with a build script below it
# (crc32fast here, and all that depends on it) from the host triple as well, so symbol hashes, and
# with them the order of code and constants in the library, differed between a macOS and a Linux
# build of the same sources (#169, seen with CARGO_TERM_VERBOSE on both). For target crates the
# value becomes the package name and version, which is all that has to tell them apart here.
rustc=$1
shift
for a in "$@"; do
  if [ "$a" = --target ]; then
    args=()
    for b in "$@"; do
      case $b in metadata=*) b=metadata=$CARGO_PKG_NAME-$CARGO_PKG_VERSION ;; esac
      args+=("$b")
    done
    exec "$rustc" "${args[@]}"
  fi
done
exec "$rustc" "$@"
