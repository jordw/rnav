package dispatch

import (
	"testing"

	"github.com/jordw/rnav/internal/testhome"
)

// Tests here index throwaway repositories: keep their data out of ~/.rnav.
func TestMain(m *testing.M) { testhome.Main(m) }
