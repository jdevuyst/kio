module Main where
import qualified Collision.Types.Api.Locked as Locked
main :: IO ()
main = Locked.get `seq` pure ()
