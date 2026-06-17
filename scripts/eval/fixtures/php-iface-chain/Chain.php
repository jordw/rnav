<?php
interface Reader {
    public function fetch(): string;
}

interface CachedReader extends Reader {
    public function flush(): void;
}

class MemoryStore implements CachedReader {
    private string $cached = "data";
    public function fetch(): string { return $this->cached; }
    public function flush(): void { $this->cached = ""; }
}
