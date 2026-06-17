<?php
class Counter {
    private int $v = 0;
    public function value(): int { return $this->v; }
    public function increment(): void { $this->v++; }
    private function reset(): void { $this->v = 0; }
    public function bump(): int {
        $this->reset();
        $this->increment();
        return $this->value();
    }
}
