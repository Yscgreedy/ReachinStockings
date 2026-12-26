#pragma once

#include "CoreMinimal.h"
#include "MeshDescription.h"
#include "ReachinCore.h"

class UStaticMesh;

namespace Reachin
{
extern const FName SourceVertexAttribute;
extern const FName SourceCornerAttribute;
extern const FName StockingMaterialSlot;

FVector CoreDirectionToUE(const FVector& Value);
FVector UEDirectionToCore(const FVector& Value);

struct FGenerateInput
{
    UStaticMesh* Body = nullptr;  // null: bundled mannequin
    FVector ComponentScale = FVector::OneVector;
    FString PlacementKey;  // optional identity for a selected actor
    FString Recipe;
    FString DestinationPackage;
    bool bGenerateNativeMaterial = false;
    // Explicit editor opt-in; geometry-only and existing material actions remain unchanged.
    bool bEnableMicroNormal = false;
    bool bEnableKnitDirection = false;  // implies micro normal, Substrate only
#if WITH_DEV_AUTOMATION_TESTS
    bool bFailAfterRebuildForTest = false;
#endif
};

bool MakeSelectedRecipe(const FString& Source, FString& Effective, FString& Error);
bool ReadBody(const UStaticMesh& Body, const FVector& ComponentScale,
    TArray<float>& Positions, TArray<uint32>& Indices, FString& Error);
bool MakeMeshDescription(const FCoreMesh& Core, const FVector& ComponentScale,
    FMeshDescription& Output, FString& Error);
bool BuildRenderMesh(UStaticMesh& Mesh, const FMeshDescription& Description, bool bMarkDirty);
bool GenerateAsset(const FGenerateInput& Input, UStaticMesh*& Output, FString& Error,
    FNativeMaterialReceipt* MaterialReceipt = nullptr);
}
