#!/bin/sh
set -eu

exec wget -q -O /dev/null http://127.0.0.1:7070/health
