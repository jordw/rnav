<?php
require_once __DIR__ . "/lib.php";

// String literal mentioning compute_value should NOT be rewritten.
$label = "compute_value";
echo $label . " => " . caller() . "
";
