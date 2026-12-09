#!/usr/bin/perl
# The stand-in agent: on its first run it starts three stand-in writers, then
# waits forever, as the agent would while a flash runs.
use strict; use POSIX qw(setsid); use IO::Handle;
my $dir = $ARGV[0];
open(my $log, ">>", "$dir/job.log"); $log->autoflush(1);
print $log time(), " job $$ pgid ", getpgrp(), "\n";
if (! -e "$dir/started") {
  open(my $m, ">", "$dir/started"); close $m;
  for my $kind ("A-nosetsid", "B-setsid", "C-setsid-ignore") {
    my $pid = fork();
    if ($pid == 0) {
      setsid() if $kind ne "A-nosetsid";
      if ($kind eq "C-setsid-ignore") { $SIG{$_} = "IGNORE" for qw(HUP TERM INT); }
      else { $SIG{TERM} = sub { open(my $f, ">>", "$dir/$kind.log"); print $f time(), " SIGTERM\n"; exit 1 };
             $SIG{HUP} = sub { open(my $f, ">>", "$dir/$kind.log"); print $f time(), " SIGHUP\n"; exit 1 }; }
      open(my $f, ">>", "$dir/$kind.log"); $f->autoflush(1);
      print $f time(), " start $$ pgid ", getpgrp(), "\n";
      for (1..90) { sleep 1; print $f time(), " alive\n"; }
      print $f time(), " done\n"; exit 0;
    }
    open(my $p, ">", "$dir/$kind.pid"); print $p "$pid\n"; close $p;
  }
}
sleep 100000;
