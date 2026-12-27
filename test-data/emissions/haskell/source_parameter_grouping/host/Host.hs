{-# LANGUAGE FlexibleInstances, MultiParamTypeClasses, PackageImports, RankNTypes, TypeApplications, TypeFamilies #-}
module Main (main) where
import Data.IORef
import "source-parameter-grouping" SourceParameters.Host.Modules.Api (Types(..))
import qualified "source-parameter-grouping" SourceParameters.Host.Modules.Api as H
import qualified "source-parameter-grouping" SourceParameters as P
import qualified "source-parameter-grouping" SourceParameters.Modules.Api as Api
import qualified "source-parameter-grouping" SourceParameters.Types.Modules.Api.Pair as Pair

data Context = Context (IORef [String])
instance H.Types Context where
  type Text Context = String
  type Box Context = Maybe
instance H.Host Context IO where
  first (Context events) left right = modifyIORef' events (++ ["first"]) >> pure (left, right)
  second (Context events) pair = modifyIORef' events (++ ["second"]) >> pure pair
  mark (Context events) note = modifyIORef' events (++ [note])
  boxEcho _ = pure

check :: (Eq a, Show a) => a -> a -> IO ()
check expected actual
  | expected == actual = pure ()
  | otherwise = error (show actual)

main :: IO ()
main = do
  events <- newIORef []
  let package = P.create (Context events)
      split :: Int -> Bool -> IO (Int, Bool)
      split = Api.split package
      packed :: (Int, Bool) -> IO (Int, Bool)
      packed = Api.packed package
      mixed :: Int -> (Bool, Char) -> IO (Int, (Bool, Char))
      mixed = Api.mixed package
      extended :: Int -> (Bool, (Char, (Int, Char))) -> IO (Int, (Bool, (Char, (Int, Char))))
      extended = Api.extended package
      leftPacked :: (Int, Bool) -> Char -> IO ((Int, Bool), Char)
      leftPacked = Api.leftPacked package
  split 7 True >>= check (7, True)
  packed (8, False) >>= check (8, False)
  mixed 9 (True, 'x') >>= check (9, (True, 'x'))
  extended 2 (False, ('x', (7, 'z'))) >>= check (2, (False, ('x', (7, 'z'))))
  leftPacked (10, False) 'y' >>= check ((10, False), 'y')
  Api.middle package ((17 :: Int, True), 'z') >>= check True
  Api.generic package (11 :: Int, True) >>= check (11, True)
  Api.generic package () >>= check ()
  Api.directUnit package
  Api.invoke package (\(left, right) -> pure (left ++ right)) "a" "b" >>= check "ab"
  callback <- Api.firstValue package
  callback ("c", "d") >>= check ("c", "d")
  boxed <- Api.boxedCallback package (Just (\(left, right) -> pure (left ++ right)))
  case boxed of
    Just step -> step ("boxed", " callback") >>= check "boxed callback"
    Nothing -> error "boxed callback disappeared"
  genericBox <- Api.boxedGeneric package (Just (\(left, right) -> pure (left + right)))
  case genericBox of
    Just step -> step (14 :: Int, 15) >>= check 29
    Nothing -> error "generic boxed callback disappeared"
  genericApplication <- Api.appliedGeneric package (Just (\(left, right) -> pure (left ++ right)))
  case genericApplication of
    Just step -> step ("generic", " application") >>= check "generic application"
    Nothing -> error "higher-kinded callback disappeared"
  later <- Api.returned package "e"
  readIORef events >>= check ["first", "second", "unit", "first", "head"]
  later "f" >>= check ("e", "f")
  readIORef events >>= check ["first", "second", "unit", "first", "head", "tail"]
  pair <- Pair.mk package (12 :: Int, 13)
  Pair.get package pair >>= check (12, 13)
  putStrLn "source grouping ok"
