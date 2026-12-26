#include "ReachinStaticMesh.h"

#if WITH_DEV_AUTOMATION_TESTS

#include "Dom/JsonObject.h"
#include "Editor.h"
#include "Engine/StaticMesh.h"
#include "HAL/FileManager.h"
#include "Materials/MaterialInterface.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Misc/AutomationTest.h"
#include "Misc/Crc.h"
#include "Misc/CommandLine.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "Misc/FileHelper.h"
#include "Misc/PackageName.h"
#include "Serialization/JsonReader.h"
#include "Serialization/JsonSerializer.h"
#include "Serialization/JsonWriter.h"
#include "StaticMeshAttributes.h"
#include "StaticMeshCompiler.h"
#include "StaticMeshResources.h"
#include "StaticMeshOperations.h"
#include "UObject/Package.h"
#include "UObject/SavePackage.h"
#include "UObject/StrongObjectPtr.h"

namespace
{
constexpr const TCHAR* FrozenPackage = TEXT("/Game/ReachinStockingsQA/FrozenStockings");
constexpr const TCHAR* FrozenObject = TEXT("/Game/ReachinStockingsQA/FrozenStockings.FrozenStockings");

bool ReadJson(const FString& R, TSharedPtr<FJsonObject>& Json)
{
    FString Text;
    return FFileHelper::LoadFileToString(Text, *R)
        && FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Text), Json)
        && Json.IsValid();
}

bool Near3(const FVector& A, const TArray<TSharedPtr<FJsonValue>>& B, double Tolerance)
{
    return B.Num() >= 3 && A.Equals(FVector(B[0]->AsNumber(), B[1]->AsNumber(), B[2]->AsNumber()), Tolerance);
}

bool RenderMatchesSource(UStaticMesh& Asset)
{
    if (Asset.IsCompiling())
    {
        FStaticMeshCompilingManager::Get().FinishCompilation({&Asset});
    }
    const FMeshDescription* Mesh = Asset.GetMeshDescription(0);
    const FStaticMeshRenderData* Render = Asset.GetRenderData();
    return Mesh && Render && Asset.HasValidRenderData(true, 0)
        && Render->LODResources.Num() == 1
        && Render->LODResources[0].GetNumTriangles() == Mesh->Triangles().Num();
}

bool CheckFrozen(FAutomationTestBase& Test, const FMeshDescription& Mesh)
{
    TSharedPtr<FJsonObject> Expected;
    const FString Path = Reachin::PluginRelativePath(TEXT("Resources/qa/asset-v1-expected.json"));
    if (!Test.TestTrue(TEXT("Load frozen #60 JSON; stage with --with-qa"), ReadJson(Path, Expected)))
    {
        return false;
    }
    const int32 VertexCount = static_cast<int32>(Expected->GetNumberField(TEXT("vertex_count")));
    const int32 TriangleCount = static_cast<int32>(Expected->GetNumberField(TEXT("triangles")));
    if (!Test.TestEqual(TEXT("Source mesh vertices"), Mesh.Vertices().Num(), VertexCount)
        || !Test.TestEqual(TEXT("Source mesh triangles"), Mesh.Triangles().Num(), TriangleCount))
    {
        return false;
    }
    const auto VertexMap = Mesh.VertexAttributes().GetAttributesRef<int32>(Reachin::SourceVertexAttribute);
    const auto CornerMap = Mesh.VertexInstanceAttributes().GetAttributesRef<int32>(Reachin::SourceCornerAttribute);
    if (!Test.TestTrue(TEXT("Persisted vertex and corner identities"), VertexMap.IsValid() && CornerMap.IsValid()))
    {
        return false;
    }
    TArray<uint32> IndexStream;
    TArray<FVertexInstanceID> CornerIds;
    IndexStream.Init(MAX_uint32, TriangleCount * 3);
    CornerIds.Init(FVertexInstanceID(INDEX_NONE), TriangleCount * 3);
    for (const FTriangleID Triangle : Mesh.Triangles().GetElementIDs())
    {
        const auto Instances = Mesh.GetTriangleVertexInstances(Triangle);
        int32 First = INDEX_NONE;
        for (int32 K = 0; K < 3; ++K)
        {
            const int32 SourceCorner = CornerMap[Instances[K]];
            const int32 SourceVertex = VertexMap[Mesh.GetVertexInstanceVertex(Instances[K])];
            if (K == 0)
            {
                First = SourceCorner;
            }
            if (!CornerIds.IsValidIndex(SourceCorner) || IndexStream[SourceCorner] != MAX_uint32
                || SourceCorner != First + K || SourceCorner % 3 != K
                || SourceVertex < 0 || SourceVertex >= VertexCount)
            {
                Test.AddError(TEXT("Invalid source corner correspondence or triangle winding."));
                return false;
            }
            IndexStream[SourceCorner] = static_cast<uint32>(SourceVertex);
            CornerIds[SourceCorner] = Instances[K];
        }
    }
    const FString CRC = FString::Printf(TEXT("%08x"), FCrc::MemCrc32(
        IndexStream.GetData(), IndexStream.Num() * sizeof(uint32)));
    if (!Test.TestEqual(TEXT("Canonical little-endian index CRC32"), CRC, Expected->GetStringField(TEXT("index_crc32"))))
    {
        return false;
    }

    const FStaticMeshConstAttributes Attributes(Mesh);
    const auto Position = Attributes.GetVertexPositions();
    const auto Normal = Attributes.GetVertexInstanceNormals();
    const auto Tangent = Attributes.GetVertexInstanceTangents();
    const auto Sign = Attributes.GetVertexInstanceBinormalSigns();
    const auto UV = Attributes.GetVertexInstanceUVs();
    const auto& Samples = Expected->GetArrayField(TEXT("samples"));
    if (!Test.TestEqual(TEXT("Frozen geometric anchors"), Samples.Num(), 10))
    {
        return false;
    }
    bool bAll = true;
    for (const auto& Value : Samples)
    {
        const auto Sample = Value->AsObject();
        const int32 Corner = static_cast<int32>(Sample->GetNumberField(TEXT("corner")));
        const FVertexInstanceID Id = CornerIds[Corner];
        const auto& ExpectedUV = Sample->GetArrayField(TEXT("uv"));
        const auto& ExpectedT = Sample->GetArrayField(TEXT("tangent"));
        const FVector2f T = UV.Get(Id, 0);
        const bool bMatch =
            Near3(Reachin::UEDirectionToCore(FVector(Position[Mesh.GetVertexInstanceVertex(Id)])) * 0.01,
                Sample->GetArrayField(TEXT("position_m")), 1e-5)
            && Near3(Reachin::UEDirectionToCore(FVector(Normal[Id])), Sample->GetArrayField(TEXT("normal")), 1e-4)
            && Near3(Reachin::UEDirectionToCore(FVector(Tangent[Id])), ExpectedT, 1e-4)
            && FMath::IsNearlyEqual(static_cast<double>(T.X), ExpectedUV[0]->AsNumber(), 1e-6)
            && FMath::IsNearlyEqual(static_cast<double>(T.Y), ExpectedUV[1]->AsNumber(), 1e-6)
            && Sign[Id] == ExpectedT[3]->AsNumber();
        bAll &= Test.TestTrue(FString::Printf(TEXT("Independent native anchor %d (m/N/T/UV/sign)"), Corner), bMatch);
    }
    return bAll;
}

bool CheckWindingAndUV(FAutomationTestBase& Test)
{
    // Asymmetric, with nonzero Y/Z, so axes, winding and V cannot accidentally cancel.
    const FVector3f P[3] = {
        FVector3f(0.3f, 0.1f, -0.2f), FVector3f(1.0f, 0.3f, -0.3f), FVector3f(0.1f, 0.7f, 0.4f),
    };
    const FVector3f Edge1 = P[1] - P[0];
    const FVector3f Edge2 = P[2] - P[0];
    const FVector3f N = FVector3f::CrossProduct(Edge1, Edge2).GetSafeNormal();
    const FVector3f T = Edge1.GetSafeNormal();
    Reachin::FCoreMesh Core;
    Core.bHasTangents = true;
    for (int32 I = 0; I < 3; ++I)
    {
        ReachinVertex V{};
        for (int32 Axis = 0; Axis < 3; ++Axis)
        {
            V.position[Axis] = P[I][Axis];
            V.normal[Axis] = N[Axis];
            V.tangent[Axis] = T[Axis];
        }
        V.tangent[3] = -1.0f;
        V.uv[0] = I == 1 ? 0.82f : 0.12f;
        V.uv[1] = I == 2 ? 0.71f : 0.23f;
        Core.Vertices.Add(V);
        Core.Indices.Add(static_cast<uint32>(I));
    }

    FString Error;
    FMeshDescription Mesh;
    if (!Reachin::MakeMeshDescription(Core, FVector::OneVector, Mesh, Error))
    {
        Test.AddError(Error);
        return false;
    }
    FStaticMeshOperations::ComputeTriangleTangentsAndNormals(Mesh);
    const FStaticMeshAttributes A(Mesh);
    const FVector3f EngineN = A.GetTriangleNormals()[FTriangleID(0)];
    const FVector3f ExpectedN(N.Z, -N.X, N.Y);
    const auto InstanceUV = A.GetVertexInstanceUVs().Get(FVertexInstanceID(0), 0);
    const float Sign = A.GetVertexInstanceBinormalSigns()[FVertexInstanceID(0)];
    const FVector3f ResolvedB = Sign * FVector3f::CrossProduct(
        A.GetVertexInstanceNormals()[FVertexInstanceID(0)], A.GetVertexInstanceTangents()[FVertexInstanceID(0)]);
    const FVector3f CanonicalTopB = FVector3f::CrossProduct(N, T);
    const FVector3f ExpectedB(CanonicalTopB.Z, -CanonicalTopB.X, CanonicalTopB.Y);
    if (!Test.TestTrue(TEXT("UE evaluates outward triangle winding"), EngineN.Equals(ExpectedN, 1e-4f))
        || !Test.TestTrue(TEXT("Unwrapped UV uses a single V flip"), InstanceUV.Equals(FVector2f(0.12f, 0.77f), 1e-6f))
        || !Test.TestTrue(TEXT("Engine binormal sign reconstructs expected B"), ResolvedB.Equals(ExpectedB, 1e-4f)))
    {
        return false;
    }

    Swap(Core.Indices[1], Core.Indices[2]);
    FMeshDescription Wrong;
    if (!Reachin::MakeMeshDescription(Core, FVector::OneVector, Wrong, Error))
    {
        Test.AddError(Error);
        return false;
    }
    FStaticMeshOperations::ComputeTriangleTangentsAndNormals(Wrong);
    const FStaticMeshAttributes WrongAttributes(Wrong);
    return Test.TestTrue(TEXT("Reversed-index negative is detected by UE face normal"),
        WrongAttributes.GetTriangleNormals()[FTriangleID(0)].Equals(-ExpectedN, 1e-4f))
        && Test.TestFalse(TEXT("Unflipped-V negative differs"), InstanceUV.Equals(FVector2f(0.12f, 0.23f), 1e-6f))
        && Test.TestFalse(TEXT("Wrong sign negative differs"), (-ResolvedB).Equals(ExpectedB, 1e-4f));
}

bool LoadReferenceBody(FMeshDescription& Mesh, const FVector& Scale)
{
    TArray<FString> Lines;
    if (!FFileHelper::LoadFileToStringArray(Lines,
        *Reachin::PluginRelativePath(TEXT("Resources/qa/cc0_female_lower.obj"))))
    {
        return false;
    }
    FStaticMeshAttributes Attributes(Mesh);
    Attributes.Register();
    auto Positions = Attributes.GetVertexPositions();
    const FPolygonGroupID Group = Mesh.CreatePolygonGroup();
    TArray<FVertexID> Ids;
    for (const FString& Line : Lines)
    {
        TArray<FString> Parts;
        if (Line.StartsWith(TEXT("v ")))
        {
            Line.ParseIntoArrayWS(Parts);
            if (Parts.Num() != 4)
            {
                return false;
            }
            const FVector Core(FCString::Atod(*Parts[1]), FCString::Atod(*Parts[2]), FCString::Atod(*Parts[3]));
            const FVector NativeCm(Core.Z * 100 + 11, -Core.X * 100 + 7, Core.Y * 100 + 23);
            const FVertexID Id = Mesh.CreateVertex();
            Positions[Id] = FVector3f(NativeCm / Scale);
            Ids.Add(Id);
        }
        else if (Line.StartsWith(TEXT("f ")))
        {
            Line.ParseIntoArrayWS(Parts);
            for (int32 I = 2; I + 1 < Parts.Num(); ++I)
            {
                const int32 IDs[3] = {FCString::Atoi(*Parts[1]) - 1, FCString::Atoi(*Parts[I]) - 1,
                    FCString::Atoi(*Parts[I + 1]) - 1};
                if (!Ids.IsValidIndex(IDs[0]) || !Ids.IsValidIndex(IDs[1]) || !Ids.IsValidIndex(IDs[2]))
                {
                    return false;
                }
                const FVertexInstanceID Triangle[3] = {Mesh.CreateVertexInstance(Ids[IDs[0]]),
                    Mesh.CreateVertexInstance(Ids[IDs[1]]), Mesh.CreateVertexInstance(Ids[IDs[2]])};
                Mesh.CreateTriangle(Group, MakeArrayView(Triangle));
            }
        }
    }
    return Ids.Num() > 0 && Mesh.Triangles().Num() > 0;
}

bool CheckSelected(FAutomationTestBase& Test, const FString& Fixture, bool bNativeMaterial = false)
{
    const FVector Scale(2, 0.5, 4);
    const FVector BuildScale(0.5, 4, 2);
    FMeshDescription Source;
    if (!Test.TestTrue(TEXT("Read public CC0 mannequin into native source"), LoadReferenceBody(Source, Scale * BuildScale)))
    {
        return false;
    }
    TStrongObjectPtr<UStaticMesh> Body(NewObject<UStaticMesh>(GetTransientPackage(), NAME_None, RF_Transient));
    Body->SetNumSourceModels(1);
    Body->GetSourceModel(0).BuildSettings.BuildScale3D = BuildScale;
    Body->CreateMeshDescription(0, Source);
    UStaticMesh::FCommitMeshDescriptionParams Params;
    Params.bMarkPackageDirty = false;
    Body->CommitMeshDescription(0, Params);
    const bool bWasDirty = Body->GetPackage()->IsDirty();
    const auto BodyHash = FStaticMeshOperations::ComputeSHAHash(*Body->GetMeshDescription(0));

    // Deliberately conflicting imported recipe data, which must not renormalize the UE input.
    TSharedPtr<FJsonObject> Json;
    FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Fixture), Json);
    const TSharedRef<FJsonObject> BadAxes = MakeShared<FJsonObject>();
    BadAxes->SetStringField(TEXT("orientation"), TEXT("z_up_negative_y"));
    BadAxes->SetStringField(TEXT("units"), TEXT("cm"));
    Json->SetObjectField(TEXT("body_input"), BadAxes);
    Json->SetStringField(TEXT("body_mesh_path"), TEXT("must_not_be_read.obj"));
    Json->GetObjectField(TEXT("silhouette"))->SetNumberField(TEXT("thigh_squish"), 0.95);
    const TSharedPtr<FJsonObject> Export = Json->GetObjectField(TEXT("export"));
    Export->SetStringField(TEXT("fit_basis"), TEXT("bad_basis"));
    FString BadBasis;
    FJsonSerializer::Serialize(Json.ToSharedRef(), TJsonWriterFactory<>::Create(&BadBasis));
    FString Effective;
    FString EffectiveError;
    if (!Test.TestFalse(TEXT("Unknown authored fit basis rejected"), Reachin::MakeSelectedRecipe(BadBasis, Effective, EffectiveError)))
    {
        return false;
    }
    Export->SetStringField(TEXT("fit_basis"), TEXT("preview_shape"));
    FString Foreign;
    FJsonSerializer::Serialize(Json.ToSharedRef(), TJsonWriterFactory<>::Create(&Foreign));
    TSharedPtr<FJsonObject> EffectiveJson;
    if (!Test.TestTrue(TEXT("Selected body uses as-supplied geometry but keeps thigh_squish"),
        Reachin::MakeSelectedRecipe(Foreign, Effective, EffectiveError)
        && FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Effective), EffectiveJson)
        && EffectiveJson->GetObjectField(TEXT("export"))->GetStringField(TEXT("fit_basis")) == TEXT("target_neutral")
        && FMath::IsNearlyEqual(EffectiveJson->GetObjectField(TEXT("silhouette"))->GetNumberField(TEXT("thigh_squish")), 0.95, 1e-10)))
    {
        return false;
    }

    Reachin::FGenerateInput Input;
    Input.Body = Body.Get();
    Input.ComponentScale = Scale;
    Input.Recipe = Foreign;
    Input.DestinationPackage = bNativeMaterial ? TEXT("/Game/ReachinMaterialQA/SelectedStockings")
        : TEXT("/Game/ReachinStockingsQA/SelectedStockings");
    Input.bGenerateNativeMaterial = bNativeMaterial;
    FString Error;
    UStaticMesh* Stockings = nullptr;
    if (!Reachin::GenerateAsset(Input, Stockings, Error))
    {
        Test.AddError(Error);
        return false;
    }
    if (!Test.TestTrue(TEXT("Selected body unchanged and destination is independent"),
        Stockings != Body.Get() && Body->GetPackage()->IsDirty() == bWasDirty && RenderMatchesSource(*Stockings)
        && FStaticMeshOperations::ComputeSHAHash(*Body->GetMeshDescription(0)) == BodyHash))
    {
        return false;
    }

    if (bNativeMaterial && !Test.TestNotNull(TEXT("Selected body has distinct native material instance"),
        Cast<UMaterialInstanceConstant>(Stockings->GetMaterial(0)))) return false;

    TArray<float> ReferencePositions;
    TArray<uint32> ReferenceIndices;
    const FStaticMeshConstAttributes SrcA(Source);
    const auto Points = SrcA.GetVertexPositions();
    for (const FVertexID Id : Source.Vertices().GetElementIDs())
    {
        const FVector3f P = Points[Id];
        ReferencePositions.Add(static_cast<float>(-static_cast<double>(P.Y) * 2.0 * 0.01));
        ReferencePositions.Add(static_cast<float>(static_cast<double>(P.Z) * 8.0 * 0.01));
        ReferencePositions.Add(static_cast<float>(static_cast<double>(P.X) * 0.01));
    }
    for (const FTriangleID Id : Source.Triangles().GetElementIDs())
    {
        for (const FVertexID Point : Source.GetTriangleVertices(Id))
        {
            ReferenceIndices.Add(static_cast<uint32>(Point.GetValue()));
        }
    }
    const TSharedRef<FJsonObject> KnownAxes = MakeShared<FJsonObject>();
    KnownAxes->SetStringField(TEXT("orientation"), TEXT("y_up_positive_z"));
    KnownAxes->SetStringField(TEXT("units"), TEXT("m"));
    Json->SetObjectField(TEXT("body_input"), KnownAxes);
    Json->RemoveField(TEXT("body_mesh_path"));
    Json->SetBoolField(TEXT("body_mesh_required"), true);
    Export->SetStringField(TEXT("fit_basis"), TEXT("target_neutral"));
    FString DirectRecipe;
    FJsonSerializer::Serialize(Json.ToSharedRef(), TJsonWriterFactory<>::Create(&DirectRecipe));
    Reachin::FCoreMesh Reference;
    if (!Reachin::GenerateCoreMesh(DirectRecipe, ReferencePositions, ReferenceIndices, true, Reference, Error))
    {
        Test.AddError(Error);
        return false;
    }
    Export->SetStringField(TEXT("fit_basis"), TEXT("preview_shape"));
    FString LegacyRecipe;
    FJsonSerializer::Serialize(Json.ToSharedRef(), TJsonWriterFactory<>::Create(&LegacyRecipe));
    Reachin::FCoreMesh Legacy;
    if (!Reachin::GenerateCoreMesh(LegacyRecipe, ReferencePositions, ReferenceIndices, true, Legacy, Error))
    {
        Test.AddError(Error);
        return false;
    }
    bool bDifferent = Legacy.Vertices.Num() != Reference.Vertices.Num();
    for (int32 I = 0; !bDifferent && I < Reference.Vertices.Num(); ++I)
    {
        const auto& N = Reference.Vertices[I].position;
        const auto& P = Legacy.Vertices[I].position;
        bDifferent = FMath::Abs(N[0] - P[0]) > 1e-5f || FMath::Abs(N[1] - P[1]) > 1e-5f
            || FMath::Abs(N[2] - P[2]) > 1e-5f;
    }
    if (!Test.TestTrue(TEXT("Legacy compression control must differ from as-supplied fit"), bDifferent))
    {
        return false;
    }
    const auto& Inv = Reference.Alignment.GetValue().positions_from_canonical;
    const FVector Shift(Inv[12], Inv[13], Inv[14]);
    const FMeshDescription* Dest = Stockings->GetMeshDescription(0);
    if (!Test.TestTrue(TEXT("Explicit result uses a nonzero core recentering"),
        Shift.Size() > 0.04 && Dest && Dest->Vertices().Num() == Reference.Vertices.Num()))
    {
        return false;
    }
    const FStaticMeshConstAttributes DestA(*Dest);
    const auto DestPoints = DestA.GetVertexPositions();
    const auto DestIds = Dest->VertexAttributes().GetAttributesRef<int32>(Reachin::SourceVertexAttribute);
    const FTransform Place(FRotator(0, 37, 0), FVector(500, 210, -70), Scale);
    const FTransform Rigid(Place.GetRotation(), Place.GetTranslation(), FVector::OneVector);
    double WorstCm = 0;
    for (const FVertexID Id : Dest->Vertices().GetElementIDs())
    {
        const int32 Index = DestIds[Id];
        if (!Reference.Vertices.IsValidIndex(Index))
        {
            Test.AddError(TEXT("Selected LOD0 source identities do not match reference."));
            return false;
        }
        const ReachinVertex& V = Reference.Vertices[Index];
        const FVector Placed = Place.TransformPosition(FVector(DestPoints[Id]));
        const FVector Canon = FVector(V.position[0], V.position[1], V.position[2]) + Shift;
        const FVector Known = Rigid.TransformPosition(FVector(Canon.Z * 100, -Canon.X * 100, Canon.Y * 100));
        WorstCm = FMath::Max(WorstCm, FVector::Distance(Placed, Known));
    }
    Test.AddInfo(FString::Printf(TEXT("Selected native placement vs independent ABI: max %.8f cm"), WorstCm));
    Input.ComponentScale.X = -1;
    UStaticMesh* Nope = nullptr;
    const bool bRejected = !Reachin::GenerateAsset(Input, Nope, Error);
    return Test.TestTrue(TEXT("Selected body positive scale/alignment/placement"), WorstCm <= 0.001)
        && Test.TestTrue(TEXT("Mirrored component rejected without replacing mesh"),
            bRejected && Nope == nullptr && Stockings->GetMeshDescription(0) == Dest);
}
}

namespace Reachin
{
bool CheckSelectedWithNativeMaterial(FAutomationTestBase& Test, const FString& Fixture)
{
    return CheckSelected(Test, Fixture, true);
}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinUEGenerate, "ReachinStockings.UE68.Generate",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinUEGenerate::RunTest(const FString& Parameters)
{
    if (!TestFalse(TEXT("Generate only in a fresh disposable project"),
        FPackageName::DoesPackageExist(FrozenPackage)) || !CheckWindingAndUV(*this))
    {
        return false;
    }
    FString Fixture;
    FString Error;
    if (!Reachin::ReadRecipe(Reachin::PluginRelativePath(TEXT("Resources/black.rsk.json")), Fixture, Error))
    {
        AddError(Error);
        return false;
    }
    Reachin::FGenerateInput Input;
    Input.Recipe = Fixture;
    Input.DestinationPackage = FrozenPackage;
    UStaticMesh* Result = nullptr;
    if (!Reachin::GenerateAsset(Input, Result, Error))
    {
        AddError(Error);
        return false;
    }
    if (!TestTrue(TEXT("Native mesh and render LOD available"), Result && RenderMatchesSource(*Result))
        || !CheckFrozen(*this, *Result->GetMeshDescription(0)))
    {
        return false;
    }
    const auto OriginalHash = FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0));
    UMaterialInterface* Override = LoadObject<UMaterialInterface>(nullptr,
        TEXT("/Engine/EngineMaterials/EmissiveMeshMaterial.EmissiveMeshMaterial"));
    if (!TestNotNull(TEXT("Distinct engine material for preservation control"), Override))
    {
        return false;
    }
    Result->SetMaterial(0, Override);

    UStaticMesh* Current = nullptr;
    Input.Recipe = TEXT("not a recipe");
    if (!TestTrue(TEXT("Failed rebuild preserves destination"),
        !Reachin::GenerateAsset(Input, Current, Error) && Current == nullptr
        && FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0)) == OriginalHash))
    {
        return false;
    }
    TSharedPtr<FJsonObject> ChangedJson;
    FJsonSerializer::Deserialize(TJsonReaderFactory<>::Create(Fixture), ChangedJson);
    const TSharedPtr<FJsonObject> Cut = ChangedJson->GetObjectField(TEXT("silhouette"));
    Cut->SetNumberField(TEXT("s_end"), 0.61);
    Input.Recipe.Reset();
    FJsonSerializer::Serialize(ChangedJson.ToSharedRef(), TJsonWriterFactory<>::Create(&Input.Recipe));
    const bool bWasDirty = Result->GetPackage()->IsDirty();
    Input.bFailAfterRebuildForTest = true;
    if (!TestTrue(TEXT("Injected in-place rebuild failure restores original mesh, material and dirty flag"),
        !Reachin::GenerateAsset(Input, Current, Error) && Current == nullptr
        && Result->GetPackage()->IsDirty() == bWasDirty && RenderMatchesSource(*Result)
        && Result->GetMaterial(0) == Override
        && FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0)) == OriginalHash))
    {
        return false;
    }
    Input.bFailAfterRebuildForTest = false;
    auto& Settings = Result->GetSourceModel(0).BuildSettings;
    Settings.bRecomputeTangents = true;
    const bool bUnsafeSettingsRejected = !Reachin::GenerateAsset(Input, Current, Error);
    Settings.bRecomputeTangents = false;
    if (!TestTrue(TEXT("Destination build settings that would recompute tangent frames are rejected"),
        bUnsafeSettingsRejected && Current == nullptr
        && FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0)) == OriginalHash))
    {
        return false;
    }
    if (!Reachin::GenerateAsset(Input, Current, Error))
    {
        AddError(Error);
        return false;
    }
    const auto NewHash = FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0));
    if (!TestTrue(TEXT("Recipe update replaces the same asset"), Current == Result && NewHash != OriginalHash
            && RenderMatchesSource(*Result) && Result->GetMaterial(0) == Override)
        || !TestTrue(TEXT("Editor Undo succeeds"), GEditor && GEditor->UndoTransaction())
        || !TestTrue(TEXT("Editor Undo restores the matching render mesh"), RenderMatchesSource(*Result))
        || !CheckFrozen(*this, *Result->GetMeshDescription(0))
        || !TestTrue(TEXT("Editor Redo restores the new mesh"),
            GEditor->RedoTransaction() && RenderMatchesSource(*Result)
            && FStaticMeshOperations::ComputeSHAHash(*Result->GetMeshDescription(0)) == NewHash)
        || !TestTrue(TEXT("Restore frozen state by Undo"), GEditor->UndoTransaction()))
    {
        return false;
    }

    Reachin::FGenerateInput Foreign = Input;
    Foreign.DestinationPackage = TEXT("/Game/ReachinStockingsQA/ForeignMesh");
    UPackage* ForeignPackage = CreatePackage(*Foreign.DestinationPackage);
    UStaticMesh* ForeignMesh = NewObject<UStaticMesh>(ForeignPackage, TEXT("ForeignMesh"),
        RF_Public | RF_Standalone);
    if (!TestTrue(TEXT("Unowned destination is not overwritten"),
        !Reachin::GenerateAsset(Foreign, Current, Error) && Current == nullptr
        && ForeignMesh->GetNumSourceModels() == 0))
    {
        return false;
    }
    if (!CheckSelected(*this, Fixture))
    {
        return false;
    }

    if (!TestTrue(TEXT("Frozen source and render are both valid before save"), RenderMatchesSource(*Result))
        || !CheckFrozen(*this, *Result->GetMeshDescription(0)))
    {
        return false;
    }
    FSavePackageArgs SaveArgs;
    SaveArgs.TopLevelFlags = RF_Public | RF_Standalone;
    const FString File = FPackageName::LongPackageNameToFilename(FrozenPackage, FPackageName::GetAssetPackageExtension());
    if (!IFileManager::Get().MakeDirectory(*FPaths::GetPath(File), true)
        || !UPackage::SavePackage(Result->GetPackage(), Result, *File, SaveArgs))
    {
        AddError(TEXT("Saving the independent frozen native static mesh failed."));
        return false;
    }
    AddInfo(TEXT("REACHIN_UE68_GENERATE_PASS frozen 3164V/5306T f95bcbac, 10 geometry anchors, selected and undo verified"));
    return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinUEReopen, "ReachinStockings.UE68.Reopen",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinUEReopen::RunTest(const FString& Parameters)
{
    UStaticMesh* Asset = LoadObject<UStaticMesh>(nullptr, FrozenObject);
    if (!TestNotNull(TEXT("Load saved .uasset in a fresh editor"), Asset)
        || !TestTrue(TEXT("Reloaded native LOD0 and matching render mesh"), RenderMatchesSource(*Asset))
        || !CheckFrozen(*this, *Asset->GetMeshDescription(0)))
    {
        return false;
    }
    Reachin::FGenerateInput Input;
    Input.DestinationPackage = FrozenPackage;
    FString Error;
    UStaticMesh* Rebuilt = nullptr;
    if (!Reachin::ReadRecipe(Reachin::PluginRelativePath(TEXT("Resources/black.rsk.json")), Input.Recipe, Error)
        || !Reachin::GenerateAsset(Input, Rebuilt, Error))
    {
        AddError(Error);
        return false;
    }
    if (!TestTrue(TEXT("Saved ownership survives reopen and regenerates the same native asset"),
        Rebuilt == Asset && RenderMatchesSource(*Asset)) || !CheckFrozen(*this, *Asset->GetMeshDescription(0)))
    {
        return false;
    }
    AddInfo(TEXT("REACHIN_UE68_REOPEN_PASS saved .uasset, 10 geometry anchors, persisted ownership"));
    return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinUECoreError, "ReachinStockings.UE68.CoreError",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinUECoreError::RunTest(const FString& Parameters)
{
    // Set exactly one of these on copies of the QA project, never on the valid install.
    const bool bMissing = FParse::Param(FCommandLine::Get(), TEXT("ReachinExpectMissingCore"));
    const bool bIncompatible = FParse::Param(FCommandLine::Get(), TEXT("ReachinExpectIncompatibleCore"));
    if (!TestTrue(TEXT("Select one explicit core failure fixture"), bMissing != bIncompatible))
    {
        return false;
    }
    FString Recipe;
    FString Error;
    if (!Reachin::ReadRecipe(Reachin::PluginRelativePath(TEXT("Resources/black.rsk.json")), Recipe, Error))
    {
        AddError(Error);
        return false;
    }
    Reachin::FCoreMesh Core;
    const bool bRejected = !Reachin::GenerateCoreMesh(Recipe, {}, {}, false, Core, Error);
    if (!TestTrue(TEXT("Core error is clear without changing assets or preventing editor load"),
        bRejected && Error.Contains(bMissing ? TEXT("DLL is missing") : TEXT("Incompatible ReachinStockings core ABI"))))
    {
        AddError(Error);
        return false;
    }
    AddInfo(FString::Printf(TEXT("REACHIN_UE68_CORE_ERROR_PASS %s"), *Error));
    return true;
}

#endif
