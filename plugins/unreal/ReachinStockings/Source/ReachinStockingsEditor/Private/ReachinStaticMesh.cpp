#include "ReachinStaticMesh.h"
#include "ReachinMaterialAssets.h"

#include "AssetRegistry/AssetRegistryModule.h"
#include "Dom/JsonObject.h"
#include "Engine/StaticMesh.h"
#include "Materials/Material.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Misc/PackageName.h"
#include "ScopedTransaction.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "Serialization/JsonWriter.h"
#include "StaticMeshAttributes.h"
#include "UObject/MetaData.h"
#include "UObject/Package.h"
#include "UObject/StrongObjectPtr.h"
#include "UObject/UObjectGlobals.h"

namespace Reachin
{
const FName SourceVertexAttribute(TEXT("ReachinSourceVertex"));
const FName SourceCornerAttribute(TEXT("ReachinSourceCorner"));
const FName StockingMaterialSlot(TEXT("ReachinStocking"));

namespace
{
const TCHAR* OwnerField = TEXT("ReachinStockings.Owner.V1");
constexpr int32 MaxBodyVertices = 4 * 1024 * 1024;
constexpr int32 MaxBodyTriangles = 4 * 1024 * 1024;

bool PositiveScale(const FVector& S)
{
    return !S.ContainsNaN() && S.GetMin() >= 1e-6 && S.GetMax() <= 1e6;
}

FVector Load3(const float (&Values)[3])
{
    return FVector(Values[0], Values[1], Values[2]);
}

bool GetAlignmentTranslation(const ReachinBodyAlignment& A, FVector& Shift)
{
    // We supplied Y-up/+Z meters explicitly. Only the core recentering translation is expected.
    // Read the returned column-major inverse, and reject incompatible linear/projective transforms.
    for (int32 I = 0; I < 16; ++I)
    {
        const double P = A.positions_from_canonical[I];
        const double C = A.canonical_from_positions[I];
        if (!FMath::IsFinite(P) || !FMath::IsFinite(C))
        {
            return false;
        }
        if (I >= 12 && I <= 14)
        {
            if (!FMath::IsNearlyZero(P + C, 1e-8))
            {
                return false;
            }
        }
        else
        {
            const double Expected = (I % 5 == 0) ? 1.0 : 0.0;
            if (!FMath::IsNearlyEqual(P, Expected, 1e-8) || !FMath::IsNearlyEqual(C, Expected, 1e-8))
            {
                return false;
            }
        }
    }
    Shift = FVector(A.positions_from_canonical[12], A.positions_from_canonical[13],
        A.positions_from_canonical[14]);
    return true;
}

bool ValidDestPackage(const FString& Name)
{
    return Name.StartsWith(TEXT("/Game/")) && FPackageName::IsValidLongPackageName(Name);
}

FString SourceIdentity(const FGenerateInput& Input)
{
    return Input.Body ? Input.Body->GetPathName() + TEXT("|") + Input.PlacementKey : TEXT("Bundled");
}

bool HasStockingBuildSettings(UStaticMesh& Mesh)
{
    const FStaticMeshSourceModel& Source = Mesh.GetSourceModel(0);
    const FMeshBuildSettings& S = Source.BuildSettings;
    const auto& Reduction = Source.ReductionSettings;
    return S.BuildScale3D == FVector::OneVector && !S.bRecomputeNormals && !S.bRecomputeTangents
        && !S.bGenerateLightmapUVs && !S.bRemoveDegenerates
        && S.bUseFullPrecisionUVs && S.bUseHighPrecisionTangentBasis && !Mesh.GetNaniteSettings().bEnabled
        && Reduction.PercentTriangles == 1.0f && Reduction.PercentVertices == 1.0f
        && Reduction.MaxDeviation == 0.0f;
}

void SetStockingBuildSettings(UStaticMesh& Mesh)
{
    Mesh.SetNumSourceModels(1);
    FMeshBuildSettings& Settings = Mesh.GetSourceModel(0).BuildSettings;
    Settings.bRecomputeNormals = false;
    Settings.bRecomputeTangents = false;
    Settings.bGenerateLightmapUVs = false;
    Settings.bRemoveDegenerates = false;
    Settings.bUseFullPrecisionUVs = true;
    Settings.bUseHighPrecisionTangentBasis = true;
    Mesh.GetNaniteSettings().bEnabled = false;
    Mesh.GetSourceModel(0).ResetReductionSetting();
}
}

FVector CoreDirectionToUE(const FVector& V)
{
    // Core forward/left/up (+Z,+X,+Y) -> UE forward/right/up (+X,+Y,+Z).
    return FVector(V.Z, -V.X, V.Y);
}

FVector UEDirectionToCore(const FVector& V)
{
    return FVector(-V.Y, V.Z, V.X);
}

bool MakeSelectedRecipe(const FString& Source, FString& Effective, FString& Error)
{
    TSharedPtr<FJsonObject> Object;
    const TSharedRef<TJsonReader<>> Reader = TJsonReaderFactory<>::Create(Source);
    if (!FJsonSerializer::Deserialize(Reader, Object) || !Object.IsValid())
    {
        Error = TEXT("The selected recipe is not a JSON object.");
        return false;
    }
    TSharedRef<FJsonObject> BodyInput = MakeShared<FJsonObject>();
    BodyInput->SetStringField(TEXT("orientation"), TEXT("y_up_positive_z"));
    BodyInput->SetStringField(TEXT("units"), TEXT("m"));
    Object->SetObjectField(TEXT("body_input"), BodyInput);
    Object->RemoveField(TEXT("body_mesh_path"));
    Object->SetBoolField(TEXT("body_mesh_required"), true);

    TSharedPtr<FJsonObject> Export = MakeShared<FJsonObject>();
    if (Object->HasField(TEXT("export")))
    {
        const TSharedPtr<FJsonObject>* AuthoredExport = nullptr;
        if (!Object->TryGetObjectField(TEXT("export"), AuthoredExport) || !AuthoredExport || !AuthoredExport->IsValid())
        {
            Error = TEXT("The recipe's export settings must be a JSON object.");
            return false;
        }
        Export = *AuthoredExport;
    }
    if (Export->HasField(TEXT("fit_basis")))
    {
        FString Basis;
        if (!Export->TryGetStringField(TEXT("fit_basis"), Basis)
            || (Basis != TEXT("preview_shape") && Basis != TEXT("target_neutral")))
        {
            Error = TEXT("The selected recipe has an unsupported export.fit_basis.");
            return false;
        }
    }
    // Match Blender's selected-body contract: the supplied surface may already have a cuff imprint.
    Export->SetStringField(TEXT("fit_basis"), TEXT("target_neutral"));
    Object->SetObjectField(TEXT("export"), Export);
    const TSharedRef<TJsonWriter<>> Writer = TJsonWriterFactory<>::Create(&Effective);
    if (!FJsonSerializer::Serialize(Object.ToSharedRef(), Writer))
    {
        Error = TEXT("Could not serialize the selected-mesh recipe.");
        return false;
    }
    return true;
}

bool ReadBody(const UStaticMesh& Body, const FVector& ComponentScale,
    TArray<float>& Positions, TArray<uint32>& Indices, FString& Error)
{
    if (Body.IsCompiling() || Body.GetNumSourceModels() < 1 || !PositiveScale(ComponentScale))
    {
        Error = TEXT("Select a ready static mesh with LOD0 source geometry and positive scale.");
        return false;
    }
    const FMeshDescription* Mesh = Body.GetMeshDescription(0);
    if (!Mesh || Mesh->Vertices().Num() < 3 || Mesh->Triangles().Num() == 0
        || Mesh->Vertices().Num() > MaxBodyVertices || Mesh->Triangles().Num() > MaxBodyTriangles)
    {
        Error = TEXT("Selected body has no supported LOD0 source geometry; cooked/render-only meshes are not supported.");
        return false;
    }
    const FVector BuildScale = Body.GetSourceModel(0).BuildSettings.BuildScale3D;
    const FVector Scale = BuildScale * ComponentScale;
    if (!PositiveScale(BuildScale) || !PositiveScale(Scale))
    {
        Error = TEXT("Selected body uses a reflected, zero or unsupported build/component scale.");
        return false;
    }
    const FStaticMeshConstAttributes Attributes(*Mesh);
    const auto Points = Attributes.GetVertexPositions();

    TMap<int32, uint32> SourceIds;
    Positions.Reserve(Mesh->Vertices().Num() * 3);
    Indices.Reserve(Mesh->Triangles().Num() * 3);
    for (const FVertexID Id : Mesh->Vertices().GetElementIDs())
    {
        const FVector3f P(UEDirectionToCore(FVector(Points[Id]) * Scale) * 0.01);
        if (P.ContainsNaN())
        {
            Error = TEXT("The selected body contains an invalid transformed position.");
            return false;
        }
        SourceIds.Add(Id.GetValue(), static_cast<uint32>(Positions.Num() / 3));
        Positions.Add(P.X);
        Positions.Add(P.Y);
        Positions.Add(P.Z);
    }

    for (const FTriangleID Id : Mesh->Triangles().GetElementIDs())
    {
        const auto Triangle = Mesh->GetTriangleVertices(Id);
        if (Triangle.Num() != 3)
        {
            Error = TEXT("The body source contains an invalid triangle.");
            return false;
        }
        // Reflection plus UE's reverse-cross face convention preserves triplet order.
        for (const FVertexID Vertex : Triangle)
        {
            const uint32* Index = SourceIds.Find(Vertex.GetValue());
            if (!Index)
            {
                Error = TEXT("A body triangle references a missing source vertex.");
                return false;
            }
            Indices.Add(*Index);
        }
    }
    return true;
}

bool MakeMeshDescription(const FCoreMesh& Core, const FVector& ComponentScale,
    FMeshDescription& Output, FString& Error)
{
    if (!PositiveScale(ComponentScale) || !Core.bHasTangents || Core.Vertices.Num() < 3
        || Core.Indices.Num() < 3 || Core.Indices.Num() % 3 != 0)
    {
        Error = TEXT("LOD0 has no validated tangent basis or its mesh/scale is invalid. No asset was modified.");
        return false;
    }
    FVector Shift = FVector::ZeroVector;
    if (Core.Alignment.IsSet() && !GetAlignmentTranslation(Core.Alignment.GetValue(), Shift))
    {
        Error = TEXT("The core returned an unexpected selected-body alignment.");
        return false;
    }

    struct FNativeVertex
    {
        FVector3f Normal;
        FVector3f Tangent;
        FVector2f UV;
        float Sign;
    };

    FMeshDescription Mesh;
    FStaticMeshAttributes Attributes(Mesh);
    Attributes.Register();
    Mesh.VertexAttributes().RegisterAttribute<int32>(SourceVertexAttribute, 1, -1, EMeshAttributeFlags::None);
    Mesh.VertexInstanceAttributes().RegisterAttribute<int32>(SourceCornerAttribute, 1, -1, EMeshAttributeFlags::None);
    auto Points = Attributes.GetVertexPositions();
    auto Normals = Attributes.GetVertexInstanceNormals();
    auto Tangents = Attributes.GetVertexInstanceTangents();
    auto Signs = Attributes.GetVertexInstanceBinormalSigns();
    auto UVs = Attributes.GetVertexInstanceUVs();
    auto Colors = Attributes.GetVertexInstanceColors();
    auto SourceVertex = Mesh.VertexAttributes().GetAttributesRef<int32>(SourceVertexAttribute);
    auto SourceCorner = Mesh.VertexInstanceAttributes().GetAttributesRef<int32>(SourceCornerAttribute);
    UVs.SetNumChannels(1);
    const FPolygonGroupID Group = Mesh.CreatePolygonGroup();
    Attributes.GetPolygonGroupMaterialSlotNames()[Group] = StockingMaterialSlot;

    TArray<FVertexID> VertexIds;
    TArray<FNativeVertex> Native;
    VertexIds.Reserve(Core.Vertices.Num());
    Native.Reserve(Core.Vertices.Num());
    for (int32 I = 0; I < Core.Vertices.Num(); ++I)
    {
        const ReachinVertex& V = Core.Vertices[I];
        const FVector P = CoreDirectionToUE(Load3(V.position) + Shift) * 100.0 / ComponentScale;
        const FVector N = (CoreDirectionToUE(Load3(V.normal)) * ComponentScale).GetSafeNormal();
        const FVector Tangent = CoreDirectionToUE(FVector(V.tangent[0], V.tangent[1], V.tangent[2])) / ComponentScale;
        const FVector T = (Tangent - N * FVector::DotProduct(N, Tangent)).GetSafeNormal();
        // The spatial reflection negates B's sign; a top-left V flip negates it again.
        const FVector2f UV(V.uv[0], 1.0f - V.uv[1]);
        const FVector3f Position(P);
        if (Position.ContainsNaN() || N.ContainsNaN() || T.ContainsNaN() || N.IsNearlyZero()
            || T.IsNearlyZero() || !FMath::IsFinite(UV.X) || !FMath::IsFinite(UV.Y)
            || (V.tangent[3] != 1.0f && V.tangent[3] != -1.0f))
        {
            Error = TEXT("The core LOD0 contains an invalid position, UV or tangent frame.");
            return false;
        }
        const FVertexID Id = Mesh.CreateVertex();
        Points[Id] = Position;
        SourceVertex[Id] = I;
        VertexIds.Add(Id);
        Native.Add(FNativeVertex{FVector3f(N), FVector3f(T), UV, V.tangent[3]});
    }
    for (int32 I = 0; I < Core.Indices.Num(); I += 3)
    {
        const uint32 A = Core.Indices[I];
        const uint32 B = Core.Indices[I + 1];
        const uint32 C = Core.Indices[I + 2];
        const uint32 Count = static_cast<uint32>(VertexIds.Num());
        if (A >= Count || B >= Count || C >= Count || A == B || B == C || A == C)
        {
            Error = TEXT("The core LOD0 index stream includes an invalid triangle.");
            return false;
        }
        FVertexInstanceID Corners[3];
        for (int32 K = 0; K < 3; ++K)
        {
            const int32 Source = static_cast<int32>(Core.Indices[I + K]);
            const FNativeVertex& Value = Native[Source];
            const FVertexInstanceID Corner = Mesh.CreateVertexInstance(VertexIds[Source]);
            Normals[Corner] = Value.Normal;
            Tangents[Corner] = Value.Tangent;
            Signs[Corner] = Value.Sign;
            UVs.Set(Corner, 0, Value.UV);
            Colors[Corner] = FVector4f(1, 1, 1, 1);
            SourceCorner[Corner] = I + K;
            Corners[K] = Corner;
        }
        Mesh.CreateTriangle(Group, MakeArrayView(Corners));
    }
    Output = MoveTemp(Mesh);
    return true;
}

bool BuildRenderMesh(UStaticMesh& Mesh, const FMeshDescription& Description, bool bMarkDirty)
{
    UStaticMesh::FBuildMeshDescriptionsParams Params;
    Params.bCommitMeshDescription = true;
    Params.bFastBuild = true;
    Params.bBuildSimpleCollision = false;
    Params.bMarkPackageDirty = bMarkDirty;
    Params.bUseHashAsGuid = true;
    auto& Precision = Params.PerLODOverrides.AddDefaulted_GetRef();
    Precision.bUseFullPrecisionUVs = true;
    Precision.bUseHighPrecisionTangentBasis = true;
    const bool bBuilt = Mesh.BuildFromMeshDescriptions({&Description}, Params);
    return bBuilt && Mesh.HasValidRenderData(true, 0) && Mesh.GetMeshDescription(0);
}

bool GenerateAsset(const FGenerateInput& Input, UStaticMesh*& Output, FString& Error,
    FNativeMaterialReceipt* MaterialReceipt)
{
    Output = nullptr;
    Error.Reset();
    if (MaterialReceipt) *MaterialReceipt = {};
    if (!IsInGameThread() || !ValidDestPackage(Input.DestinationPackage)
        || !PositiveScale(Input.ComponentScale))
    {
        Error = TEXT("Generation requires the editor game thread, a /Game destination and positive scale.");
        return false;
    }
    const FString Owner = SourceIdentity(Input);
    const FString AssetName = FPackageName::GetLongPackageAssetName(Input.DestinationPackage);
    UPackage* Package = FindPackage(nullptr, *Input.DestinationPackage);
    if (FPackageName::DoesPackageExist(Input.DestinationPackage))
    {
        Package = LoadPackage(nullptr, *Input.DestinationPackage, LOAD_None);
        if (!Package)
        {
            Error = TEXT("The destination package exists but could not load; it will not be overwritten.");
            return false;
        }
    }

    UStaticMesh* Existing = nullptr;
    if (Package)
    {
        Existing = FindObject<UStaticMesh>(Package, *AssetName);
        if (!Existing || Existing == Input.Body
            || Package->GetMetaData().GetValue(Existing, OwnerField) != Owner
            || Existing->IsCompiling() || Existing->GetNumSourceModels() != 1
            || !Existing->GetMeshDescription(0))
        {
            Error = TEXT("The destination is not a ready, single-LOD ReachinStockings asset owned by this source.");
            return false;
        }
        if (!HasStockingBuildSettings(*Existing))
        {
            Error = TEXT("The destination's build settings no longer preserve generated geometry. Restore them before rebuilding.");
            return false;
        }
    }

    TArray<FStaticMaterial> Materials;
    if (Existing)
        Materials = Existing->GetStaticMaterials();
    int32 StockingSlot = INDEX_NONE;
    for (int32 Index = 0; Index < Materials.Num(); ++Index)
    {
        if (Materials[Index].ImportedMaterialSlotName != StockingMaterialSlot) continue;
        if (StockingSlot != INDEX_NONE && Input.bGenerateNativeMaterial)
        {
            Error = TEXT("The destination has ambiguous stocking material slots; no asset was modified.");
            return false;
        }
        StockingSlot = Index;
    }
    if (StockingSlot == INDEX_NONE && Existing && Input.bGenerateNativeMaterial)
    {
        Error = TEXT("The destination's imported stocking slot is missing. Restore the slot before opting into native material; no asset was modified.");
        return false;
    }
    if (StockingSlot == INDEX_NONE)
        StockingSlot = Materials.Emplace(UMaterial::GetDefaultMaterial(MD_Surface), StockingMaterialSlot, StockingMaterialSlot);
    if (Input.bGenerateNativeMaterial && !FNativeMaterialAssets::AllowsReplacement(
        Input.DestinationPackage, Materials[StockingSlot].MaterialInterface, Error))
        return false;

    TArray<float> Positions;
    TArray<uint32> Indices;
    FString Recipe = Input.Recipe;
    if (Input.Body && (!ReadBody(*Input.Body, Input.ComponentScale, Positions, Indices, Error)
        || !MakeSelectedRecipe(Input.Recipe, Recipe, Error)))
    {
        return false;
    }
    FCoreMesh Core;
    if (!GenerateCoreMesh(Recipe, Positions, Indices, Input.Body != nullptr, Core, Error, Input.bGenerateNativeMaterial, Input.bEnableMicroNormal, Input.bEnableKnitDirection))
    {
        return false;
    }
    FMeshDescription Description;
    if (!MakeMeshDescription(Core, Input.ComponentScale, Description, Error))
    {
        return false;
    }

    // Finish loading/converting/building before editing any user asset or creating its package.
    TStrongObjectPtr<UStaticMesh> Candidate(NewObject<UStaticMesh>(GetTransientPackage(), NAME_None, RF_Transient));
    SetStockingBuildSettings(*Candidate);
    FNativeMaterialAssets Native;
    if (Input.bGenerateNativeMaterial)
    {
        if (!Core.Material || !Native.Prepare(Input.DestinationPackage, Core.Material.GetValue(),
            Materials[StockingSlot].MaterialInterface, Error))
        {
            if (Error.IsEmpty()) Error = TEXT("The requested native material payload is unavailable.");
            return false;
        }
        Materials[StockingSlot].MaterialInterface = Native.GetInstance();
    }
    Candidate->SetStaticMaterials(Materials);
    if (!BuildRenderMesh(*Candidate, Description, false))
    {
        Error = TEXT("Unreal could not stage a valid stocking mesh. No asset was modified.");
        return false;
    }

    if (!Existing)
    {
        Package = CreatePackage(*Input.DestinationPackage);
        if (!Package)
        {
            Error = TEXT("Could not create the destination package for the staged stocking.");
            return false;
        }

        // Allocate persistent source-model subobjects in their final package. Renaming a
        // transient mesh here can drop its nested bulk data during a later .uasset reload.
        UStaticMesh* NewMesh = NewObject<UStaticMesh>(Package, *AssetName, RF_Public | RF_Standalone | RF_Transactional);
        SetStockingBuildSettings(*NewMesh);
        NewMesh->SetStaticMaterials(Materials);
        if (!BuildRenderMesh(*NewMesh, Description, false))
        {
            NewMesh->ClearFlags(RF_Public | RF_Standalone);
            NewMesh->MarkAsGarbage();
            Error = TEXT("Unreal could not publish the new mesh; no asset was registered.");
            return false;
        }
        Package->GetMetaData().SetValue(NewMesh, OwnerField, *Owner);
        if (Input.bGenerateNativeMaterial)
        {
            Native.Publish();
            if (MaterialReceipt) *MaterialReceipt = Native.GetReceipt();
        }
        FAssetRegistryModule::AssetCreated(NewMesh);
        NewMesh->MarkPackageDirty();
        Output = NewMesh;
        return true;
    }

    const FMeshDescription Previous = *Existing->GetMeshDescription(0);
    const TArray<FStaticMaterial> PreviousMaterials = Existing->GetStaticMaterials();
    const bool bWasDirty = Package->IsDirty();
    FScopedTransaction Transaction(NSLOCTEXT("ReachinStockings", "Regenerate", "Regenerate ReachinStockings"));
    Existing->SetFlags(RF_Transactional);
    Existing->Modify();
    Existing->ModifyMeshDescription(0);
    Existing->SetStaticMaterials(Materials);
    bool bBuilt = BuildRenderMesh(*Existing, Description, true);
#if WITH_DEV_AUTOMATION_TESTS
    bBuilt = bBuilt && !Input.bFailAfterRebuildForTest;
#endif
    if (!bBuilt)
    {
        Existing->SetStaticMaterials(PreviousMaterials);
        const bool bRestoredRenderData = BuildRenderMesh(*Existing, Previous, bWasDirty);
        Transaction.Cancel();
        Package->SetDirtyFlag(bWasDirty);
        Error = bRestoredRenderData
            ? TEXT("Unreal could not rebuild the destination. Its prior mesh was restored.")
            : TEXT("Unreal could not rebuild or restore render data. Do not save the destination.");

        return false;
    }
    if (Input.bGenerateNativeMaterial)
    {
        Native.Publish();
        if (MaterialReceipt) *MaterialReceipt = Native.GetReceipt();
    }
    Existing->MarkPackageDirty();
    Output = Existing;
    return true;
}
}
