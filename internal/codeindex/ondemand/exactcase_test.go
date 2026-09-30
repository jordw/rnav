package ondemand

import "testing"

func TestPreferExactCase(t *testing.T) {
	cands := []SymbolInfo{{Name: "fileHash", File: "a"}, {Name: "FileHash", File: "b"}, {Name: "filehash", File: "c"}}
	if got := preferExactCase("FileHash", cands); len(got) != 1 || got[0].File != "b" {
		t.Errorf("exact spelling should win alone, got %v", got)
	}
	if got := preferExactCase("FILEHASH", cands); len(got) != 3 {
		t.Errorf("no exact spelling: keep every case-insensitive candidate, got %d", len(got))
	}
}
