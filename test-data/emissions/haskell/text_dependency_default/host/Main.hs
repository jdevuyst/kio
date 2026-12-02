import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import Text (create)
import Text.Modules.Api (echo)

main :: IO ()
main = do
  echo (create ())
  TIO.putStrLn (T.pack "readable dependency")
