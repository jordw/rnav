package main

import "path"

// RecallRow answers the question the volume survey cannot: does a cheap,
// locality-scoped round still CONTAIN edr's scope-correct oracle? Volume
// collapse (survey.go) is only attractive if recall survives it. For each
// target this reports what fraction of the oracle each scope retains:
//
//   - dir_recall:  oracle sites reachable in the same-directory candidate set
//     (the tight-round locality proxy). A low value means locality is cheap
//     because it is DROPPING real refs — the failure mode to expose.
//   - repo_recall: oracle sites reachable in the widest round. Misses here are
//     the §12.1 residual (a): refs with no textual name match (aliases, etc.).
type RecallRow struct {
	Target      string  `json:"target"`
	NOracle     int     `json:"n_oracle"`
	OracleInDir int     `json:"oracle_in_dir"`
	OracleInRepo int    `json:"oracle_in_repo"`
	DirRecall   float64 `json:"dir_recall"`
	RepoRecall  float64 `json:"repo_recall"`
	DirCands    int     `json:"dir_cands"`
	RepoCands   int     `json:"repo_cands"`
}

// recallOne overlays edr's oracle on the dir- and repo-scoped candidate sets.
func recallOne(root string, t Target) (RecallRow, error) {
	cands, err := widestRound(root, t)
	if err != nil {
		return RecallRow{}, err
	}
	oracle, err := oracleSites(root, t)
	if err != nil {
		return RecallRow{}, err
	}
	dir := path.Dir(t.File)
	repoKeys := make(map[string]bool, len(cands))
	dirKeys := map[string]bool{}
	dirCount := 0
	for _, c := range cands {
		repoKeys[c.Site.Key()] = true
		if path.Dir(c.Site.File) == dir {
			dirKeys[c.Site.Key()] = true
			dirCount++
		}
	}

	row := RecallRow{
		Target:    t.File + ":" + t.Symbol,
		NOracle:   len(oracle),
		DirCands:  dirCount,
		RepoCands: len(cands),
	}
	for k := range oracle {
		if dirKeys[k] {
			row.OracleInDir++
		}
		if repoKeys[k] {
			row.OracleInRepo++
		}
	}
	if len(oracle) > 0 {
		row.DirRecall = float64(row.OracleInDir) / float64(len(oracle))
		row.RepoRecall = float64(row.OracleInRepo) / float64(len(oracle))
	}
	return row, nil
}
