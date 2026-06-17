<?php
function make_adder(int $base): Closure {
    return function (int $x) use ($base): int {
        return $base + $x;
    };
}

function apply_closure(int $base, int $x): int {
    $add = make_adder($base);
    return $add($x);
}
