<?php
// The function calculate_total returns the doubled value.
// Note: do not confuse calculate_total with other helpers.
/**
 * Helper that depends on calculate_total semantics.
 * @see calculate_total
 */
function calculate_total(int $x): int {
    return $x * 2;
}

function caller(): int {
    return calculate_total(5);
}
