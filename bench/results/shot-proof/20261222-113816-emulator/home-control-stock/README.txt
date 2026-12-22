Stock screencap in the candidate's place, on my own emulator. In every table here the rows labelled
`candidate` are stock `screencap -p`, not the helper's shot.

For each run N (stopped early):
  adb -s <serial> shell am start -W -a android.settings.SETTINGS; sleep 2
  adb -s <serial> shell input keyevent HOME; sleep 4
  CANDIDATE="adb -s <serial> exec-out screencap -p" \
    bench/probes/screen-ui/spawn/exact.sh <serial> <out>/N 3      # table saved as N.tsv
ROUND_CHECK was not set. exact.sh as at 43f75b0.
