#!/bin/sh
# Runs the original Clone Digger (Python 2.7, in Docker) and clon on one corpus and
# prints how far their clone pairs overlap. The corpus is part of the Python 2.7
# standard library: the original cannot parse Python 3.
# Needs Docker, network access and python3. Extra arguments go to clon.
set -eu

cd "$(dirname "$0")/../.."
work=$PWD/target/parity
mkdir -p "$work/corpus"

docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$work:/work" -w /work python:2.7 sh -c '
    cp -r /usr/local/lib/python2.7/json /usr/local/lib/python2.7/email \
        /usr/local/lib/python2.7/logging /usr/local/lib/python2.7/unittest \
        /usr/local/lib/python2.7/xml /usr/local/lib/python2.7/wsgiref corpus/
    pip install -q --user --no-cache-dir clonedigger==1.1.0 2>/dev/null
    /tmp/.local/bin/clonedigger --cpd-output -o original.xml corpus >original.log 2>&1'

cargo build --release --quiet
# Status 1 means clon could not parse some files; it still reported the rest.
# The thresholds are the original's defaults; clon's own defaults are stricter.
status=0
(cd "$work/corpus" && "$OLDPWD/target/release/clon" . --distance-threshold 5 --size-threshold 5 "$@" >../clon.txt 2>../clon.log) || status=$?
if [ "$status" -gt 1 ]; then
    cat "$work/clon.log" >&2
    exit "$status"
fi
python3 scripts/parity/compare.py "$work/original.xml" "$work/clon.txt" /work/corpus/
