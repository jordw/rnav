<?php
function value(): int { return 100; }

function compute_with_shadow(): int {
    $value = 7;  // local var with same name as the global function
    return $value + value();
}

function compute_with_param(int $value): int {
    // $value parameter shadows the function name; calling value() still works
    return $value * 2 + value();
}
