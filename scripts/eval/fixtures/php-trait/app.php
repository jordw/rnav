<?php
require_once __DIR__ . "/Greeting.php";

$e = new English();
$s = new Spanish();
echo $e->hello() . " / " . $s->hello() . "
";
