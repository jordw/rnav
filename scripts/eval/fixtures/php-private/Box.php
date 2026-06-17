<?php
class Box {
    private int $payload = 42;
    private function unwrap(): int { return $this->payload; }
    public function read(): int { return $this->unwrap(); }
}
