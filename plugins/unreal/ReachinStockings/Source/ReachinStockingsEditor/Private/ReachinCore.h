#pragma once

#include "CoreMinimal.h"
#include "reachin_ffi.h"
#include "ReachinNativeMaterial.h"

namespace Reachin
{
struct FCoreMesh
{
    TArray<ReachinVertex> Vertices;
    TArray<uint32> Indices;
    TOptional<ReachinBodyAlignment> Alignment;
    bool bHasTangents = false;
    TOptional<FNativeMaterialPayload> Material;
    TOptional<FString> RenderBudgetJson;
};

FString PluginRelativePath(const TCHAR* Relative);
bool ReadRecipe(const FString& Path, FString& Json, FString& Error);
bool ValidateAbi(const ReachinAbiVersion& Version, FString& Error);
bool GenerateCoreMesh(const FString& Recipe, const TArray<float>& Positions,
    const TArray<uint32>& Indices, bool bExplicitBody, FCoreMesh& Output, FString& Error, bool bCaptureMaterial = false, bool bEnableMicroNormal = false,
    bool bEnableKnitDirection = false);
}
