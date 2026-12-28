package gin

import "testing"

func TestContextFile(t *testing.T) {
	t.Run("serve existing file", func(t *testing.T) {
		t.Run(`HEAD  request`, func(t *testing.T) {})
	})
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {})
	}
}

func helper(t *testing.T) {
	t.Run("not a test", func(t *testing.T) {})
}
