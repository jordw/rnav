<?php
function make_runner(): object {
    return new class {
        public function execute(): int { return 42; }
    };
}

function call_runner(): int {
    $r = make_runner();
    return $r->execute();
}
