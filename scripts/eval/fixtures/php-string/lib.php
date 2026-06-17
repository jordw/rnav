<?php
function compute_value(int $x): int { return $x + 1; }

function caller(): int { return compute_value(10); }
