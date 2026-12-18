{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE TypeFamilies #-}
module Host (main) where

import Control.Monad (unless)
import Data.IORef (IORef, modifyIORef', newIORef, readIORef)
import qualified BuildHaskellAbiNameCollisions as P
import qualified BuildHaskellAbiNameCollisions.Host.Modules.A.B as HostAB
import qualified BuildHaskellAbiNameCollisions.Host.Modules.A.K'_b as HostMarked
import qualified BuildHaskellAbiNameCollisions.Host.Modules.A_.B as HostTrailing
import qualified BuildHaskellAbiNameCollisions.Host.Modules.Slot0 as HostSlot
import qualified BuildHaskellAbiNameCollisions.Interface.Views.Exports.Modules.Shape.Pattern_collision as Pattern
import qualified BuildHaskellAbiNameCollisions.Interface.Views.Exports.Modules.Shape.Selector_collision as Selector
import qualified BuildHaskellAbiNameCollisions.Modules.A as A
import qualified BuildHaskellAbiNameCollisions.Modules.A.B as AB
import qualified BuildHaskellAbiNameCollisions.Modules.A.K'_b as Marked
import qualified BuildHaskellAbiNameCollisions.Modules.A_.B as Trailing
import qualified BuildHaskellAbiNameCollisions.Modules.Shape as Shape
import qualified BuildHaskellAbiNameCollisions.Modules.Slot0 as Slot
import qualified BuildHaskellAbiNameCollisions.Types.Modules.A.Foo as Foo
import qualified BuildHaskellAbiNameCollisions.Types.Modules.Api.A as TypeA
import qualified BuildHaskellAbiNameCollisions.Types.Modules.Api.A_b as TypeAB
import qualified BuildHaskellAbiNameCollisions.Types.Modules.Slot0.P as Pair
import qualified BuildHaskellAbiNameCollisions.Types.Modules.Slot0.Y as Y

data HostTypes = HostTypes (IORef [String])
instance HostAB.Types HostTypes where
  type Token HostTypes = Int
instance HostMarked.Types HostTypes where
  type Edge HostTypes = Int
instance HostTrailing.Types HostTypes where
  type Edge HostTypes = Int
instance HostSlot.Types HostTypes where
  type Value HostTypes = Int
instance HostAB.Host HostTypes IO where
  f _ = pure
  class' _ value = pure (value + 1)
  class'' _ value = pure (value * 2)
instance HostMarked.Host HostTypes IO where
  g (HostTypes calls) value = do
    modifyIORef' calls (++ ["a/_b.g"])
    pure (value + 1)
instance HostTrailing.Host HostTypes IO where
  g (HostTypes calls) value = do
    modifyIORef' calls (++ ["a_/b.g"])
    pure (value * 2)

outerSelector value = Selector.result'Y value
innerSelector value = Selector.result'Field1'Y value
outerPattern (Selector.Result nested _ _) = nested
innerPattern (Selector.Result'Field1 _ _ value) = value

qualifiedY :: Slot.Y HostTypes IO -> Slot.Y HostTypes IO
qualifiedY = id

selectorCollision package inner unit qualified =
  Shape.selectorCollision package (inner, (unit, qualifiedY qualified))

sumPattern (Pattern.IsP value) = value
sumPayloadPattern (Pattern.Result'Field1 first second) = (first, second)

main :: IO ()
main = do
  calls <- newIORef []
  let package = P.create (HostTypes calls) :: P.Package HostTypes IO
  first <- Marked.c package 10
  second <- Trailing.c package 10
  observed <- readIORef calls
  unless (first == 11 && second == 20 && observed == ["a/_b.g", "a_/b.g"]) $
    fail (show (first, second, observed))
  one <- AB.data' package 6
  two <- AB.data'' package 6
  unless ((one, two) == (7, 12)) $ fail (show (one, two))
  AB.c package
  A.bC package
  TypeAB.mk package
  TypeA.mk package
  A.k'_foo_bar package
  _ <- Foo.mk package
  innerY <- Shape.makeY package 17
  outerY <- Y.mk package 29
  returned <- selectorCollision package ((), ((), innerY)) () outerY
  let nested = outerPattern returned
  outer <- Slot.readY package (outerSelector returned)
  inner <- Shape.readY package (innerSelector nested)
  innerFromPattern <- Shape.readY package (innerPattern nested)
  unless ((outer, inner, innerFromPattern) == (29, 17, 17)) $
    fail (show (outer, inner, innerFromPattern))
  pair <- Pair.mk package (41, 53)
  sumResult <- Shape.patternCollision package (Left pair)
  case sumResult of
    Left _ -> do
      let selected = sumPattern sumResult
      unless (sumPayloadPattern selected == (41, 53)) $
        fail (show (sumPayloadPattern selected))
    Right () -> fail "product sum arm was lost"
  pure ()
