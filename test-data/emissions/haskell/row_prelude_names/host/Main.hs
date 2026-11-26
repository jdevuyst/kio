module Main where
import qualified Types
import qualified Types.Source as Api

main :: IO ()
main = do
  let pkg = Types.create () :: Types.Package () IO
  let input :: Api.Selection
      input = Right (Api.Either () ())
  value <- Api.example pkg input
  case value of
    Left (Api.Monad _ _) -> fail "wrong sum arm"
    Right (Api.Either () ()) -> putStrLn "Prelude names ok"
