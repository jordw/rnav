<?php
function step(int $x): int { return $x + 1; }

function pipeline(int $x): int {
    $a = step($x);
    $b = step($a);
    $c = step($b);
    $d = step($c);
    $e = step($d);
    $f = step($e);
    $g = step($f);
    $h = step($g);
    return step($h);
}
