<?php
namespace App;
class C {
    const S = <<<EOT
hello
EOT;
    public function f($x) {
        return <<<'NOW'
raw
NOW;
    }
}
function g() {}
