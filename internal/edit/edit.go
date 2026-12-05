package edit

import (
	"crypto/sha256"
	"encoding/hex"
	"fmt"
	"os"
)

// Use this when you already have file contents to avoid a redundant read.
func HashBytes(data []byte) string {
	sum := sha256.Sum256(data)
	return hex.EncodeToString(sum[:])[:16]
}

// FileHash returns the first 16 characters of the hex-encoded SHA256 hash of the
// file at the given path.
func FileHash(path string) (string, error) {
	data, err := os.ReadFile(path)
	if err != nil {
		return "", fmt.Errorf("filehash: %w", err)
	}
	return HashBytes(data), nil
}
