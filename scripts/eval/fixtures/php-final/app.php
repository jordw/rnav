<?php
require_once __DIR__ . "/Engine.php";

$e = new Engine();
echo $e->start() . " / " . $e->rev() . "
";
