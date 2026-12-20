use Time::HiRes qw(time);
my $meta = shift @ARGV; my $lim = shift @ARGV;
my $t = time; my $pid = fork;
if (!$pid) { setpgrp(0,0); exec @ARGV or exit 127; }
my $to = 0;
$SIG{ALRM} = sub { $to = 1; kill 9, -$pid; };
alarm $lim; waitpid $pid, 0; my $st = $?; alarm 0;
kill 9, -$pid;   # reap stragglers in the group
my $rc = ($st & 127) ? 128 + ($st & 127) : ($st >> 8);
open M, ">$meta"; printf M "rc=%d t=%.2f timeout=%d\n", $rc, time - $t, $to; close M;
exit 0;
