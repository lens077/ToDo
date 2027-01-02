package device

import (
	"context"
	"database/sql"
	"testing"
)

func TestPGReadinessClosedPool(t *testing.T) {
	db, err := sql.Open("pgx", "postgres://fixture@127.0.0.1:1/fixture")
	if err != nil {
		t.Fatal(err)
	}
	if err := db.Close(); err != nil {
		t.Fatal(err)
	}
	pg := &PG{db: db}
	if err := pg.Ready(context.Background()); err == nil {
		t.Fatal("closed database pool reported ready")
	}
	if err := NewMemory().Ready(context.Background()); err != nil {
		t.Fatal(err)
	}
}
