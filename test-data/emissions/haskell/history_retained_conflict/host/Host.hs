module Main where
import qualified Collision as Package
import qualified Collision.Interface.Views.Host.Api.First as Source
main :: IO ()
main = do
  let package = Package.create () :: Package.Package () IO
  Source.marker package
