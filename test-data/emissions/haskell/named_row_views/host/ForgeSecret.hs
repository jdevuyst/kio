module Main where
import Context (App)
import qualified RowViews.Source as Api
forge :: Api.ReadOnly App IO -> Api.WriteOnly App IO -> Api.Access App IO
forge r w = Api.Access r w "forged"
main :: IO ()
main = pure ()
