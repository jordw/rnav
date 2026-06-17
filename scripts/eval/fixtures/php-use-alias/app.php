<?php
require_once __DIR__ . "/Util.php";

use Acme\Tools\Helper as Bud;

$h = new Bud();
echo $h->describe() . "\n";
