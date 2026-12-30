--TEST--
pcntl: children, waiting, signals between instructions and waited for, exec
--EXTENSIONS--
pcntl
posix
--FILE--
<?php
$f = __DIR__ . '/ext_pcntl.tmp';
$h = fopen($f, 'w');
fwrite($h, "before\n");
ob_start();
echo "buffered\n";
$pid = pcntl_fork();
if ($pid === 0) {
    ob_end_clean();
    echo "child\n";
    fwrite($h, "child\n");
    exit(7);
}
var_dump(pcntl_waitpid($pid, $status) === $pid, pcntl_wifexited($status), pcntl_wexitstatus($status));
ob_end_flush();
fclose($h);
echo file_get_contents($f);
unlink($f);
$pid = pcntl_fork();
if ($pid === 0) { echo "falls off the end\n"; goto end; }
pcntl_wait($s, 0, $usage);
var_dump(pcntl_wexitstatus($s), count($usage));
pcntl_async_signals(true);
pcntl_signal(SIGALRM, function ($n, $info) { echo "alarm $n\n"; });
pcntl_alarm(1);
var_dump(sleep(10));
pcntl_alarm(1);
$n = 0;
pcntl_signal(SIGALRM, function () use (&$n) { $n = 1; });
while (!$n) {}
echo "loop left\n";
pcntl_sigprocmask(SIG_BLOCK, [SIGUSR1], $old);
posix_kill(posix_getpid(), SIGUSR1);
var_dump($old, pcntl_sigwaitinfo([SIGUSR1], $info), $info['pid'] === posix_getpid());
var_dump(pcntl_sigtimedwait([SIGUSR1], $info, 0, 1000000));
$pid = pcntl_fork();
if ($pid === 0) { pcntl_exec('/bin/sh', ['-c', 'echo $WORD; exit 3'], ['WORD' => 'from sh']); exit(1); }
pcntl_waitpid($pid, $status);
var_dump(pcntl_wexitstatus($status));
$pid = pcntl_fork();
if ($pid === 0) { sleep(5); exit; }
posix_kill($pid, SIGTERM);
var_dump(pcntl_waitid(P_PID, $pid, $info, WEXITED), $info['signo'], $info['status'], $info['code'] === CLD_KILLED);
var_dump(pcntl_waitpid(-1, $status), pcntl_errno() === PCNTL_ECHILD, pcntl_strerror(PCNTL_ECHILD));
try { pcntl_signal(99, SIG_IGN); } catch (ValueError $e) { echo $e->getMessage(), "\n"; }
try { pcntl_signal(SIGHUP, 'nope'); } catch (TypeError $e) { echo $e->getMessage(), "\n"; }
var_dump(pcntl_signal(SIGKILL, SIG_IGN), pcntl_signal_get_handler(SIGHUP), count(pcntl_getcpuaffinity()) > 0);
var_dump(\Pcntl\QosClass::Default);
pcntl_exec(__DIR__ . '/no-such-program');
end:
?>
--EXPECTF--
child
buffered
bool(true)
bool(true)
int(7)
before
child
falls off the end
int(0)
int(17)
alarm 14
int(9)
loop left
array(0) {
}
int(10)
bool(true)
bool(false)
from sh
int(3)
bool(true)
int(17)
int(15)
bool(true)
int(-1)
bool(true)
string(18) "No child processes"
pcntl_signal(): Argument #1 ($signal) must be less than 65
pcntl_signal(): Argument #2 ($handler) must be of type callable|int, string given

Warning: pcntl_signal(): Error assigning signal in %s on line %d
bool(false)
int(0)
bool(true)
enum(Pcntl\QosClass::Default)

Warning: pcntl_exec(): Error has occurred: (errno 2) No such file or directory in %s on line %d
