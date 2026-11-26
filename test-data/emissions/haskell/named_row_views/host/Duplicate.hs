module Main where
import qualified RowViews.Interface.Views.Exports.Source.Maybe_contact as Reply
duplicate :: (String, String)
duplicate = Reply.Result'Field1 "one" "two"
main :: IO ()
main = pure ()
