namespace Kio.Backend

/-- Expected observation order for each whole-package example. The readers
    independently check membership against the compiler's backend inventory. -/
def packageModes : List String :=
  ["js", "ts", "python", "java", "go", "rust", "rust-shared", "swift", "haskell"]

end Kio.Backend
