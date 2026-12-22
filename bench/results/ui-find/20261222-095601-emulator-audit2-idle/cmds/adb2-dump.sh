#!/bin/bash
exec <repo>/target/release/adb2 -s "$SERIAL" ui dump --via agent
