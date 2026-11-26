module Main where
import qualified Collision as Package
import qualified Collision.Types.Api.Box as Source
import qualified Collision.Types.Api.Box' as Box
main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  Source.marker package
  _ <- Box.mk package ((), ((), ()))
  pure ()
