// Test-only source; stage in an isolated already-built Reachin QA plugin, never in production.
#if WITH_DEV_AUTOMATION_TESTS
#include "Components/StaticMeshComponent.h"
#include "Components/SceneCaptureComponent2D.h"
#include "Dom/JsonObject.h"
#include "Editor.h"
#include "Engine/DirectionalLight.h"
#include "Engine/Light.h"
#include "Engine/SceneCapture2D.h"
#include "Engine/StaticMesh.h"
#include "Engine/StaticMeshActor.h"
#include "Engine/TextureRenderTarget2D.h"
#include "EngineUtils.h"
#include "FileHelpers.h"
#include "HAL/IConsoleManager.h"
#include "ImageUtils.h"
#include "Materials/Material.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/FileHelper.h"
#include "Misc/PackageName.h"
#include "Misc/Paths.h"
#include "Misc/Parse.h"
#include "RenderingThread.h"
#include "DynamicRHI.h"
#include "RHI.h"
#include "Serialization/JsonSerializer.h"
#include "Tests/AutomationEditorCommon.h"
#include "UObject/UObjectGlobals.h"

namespace
{
FString Arg(const TCHAR* Key)
{
    FString Value;
    FParse::Value(FCommandLine::Get(), Key, Value);
    return Value;
}

TArray<TSharedPtr<FJsonValue>> JsonVector(const FVector& V)
{
    return {MakeShared<FJsonValueNumber>(V.X), MakeShared<FJsonValueNumber>(V.Y), MakeShared<FJsonValueNumber>(V.Z)};
}

TSharedRef<FJsonObject> TransformReceipt(const AActor& Actor)
{
    const auto Rotation = Actor.GetActorRotation();
    const TSharedRef<FJsonObject> Object = MakeShared<FJsonObject>();
    Object->SetArrayField(TEXT("location_cm"), JsonVector(Actor.GetActorLocation()));
    Object->SetArrayField(TEXT("rotation_pitch_yaw_roll_deg"), JsonVector(FVector(Rotation.Pitch, Rotation.Yaw, Rotation.Roll)));
    Object->SetArrayField(TEXT("scale"), JsonVector(Actor.GetActorScale3D()));
    return Object;
}

bool KnownHardwareVendor()
{
    // Classification from the actual chosen RHI adapter's PCI vendor, not an assumption
    // from the command line. WARP (Microsoft) and anonymous/unknown adapters are rejected.
    return GRHIVendorId == 0x10de || GRHIVendorId == 0x1002 || GRHIVendorId == 0x8086;
}

struct FShot
{
    FString Domain, Unit, Case;
    bool bSocks = false;
    bool bShadow = true;
};

struct FShadowSortRun final : IAutomationLatentCommand
{
    FShadowSortRun(FAutomationTestBase* InTest, FString InRoot, FString InProfile)
        : Test(InTest), Root(MoveTemp(InRoot)), Profile(MoveTemp(InProfile))
    {
        for (const FString& Look : {FString(TEXT("charcoal")), FString(TEXT("mist"))})
        {
            Shots.Add({TEXT("look"), Look, TEXT("socks-on"), true, true});
            Shots.Add({TEXT("look"), Look, TEXT("socks-off"), true, false});
            Shots.Add({TEXT("look"), Look, TEXT("bare-on"), false, true});
            Shots.Add({TEXT("look"), Look, TEXT("bare-off"), false, false});
        }
        for (const FString& View : {FString(TEXT("front")), FString(TEXT("swept"))})
            for (const FString& Case : {FString(TEXT("bare")), FString(TEXT("near")), FString(TEXT("far")),
                                       FString(TEXT("pair-ab")), FString(TEXT("pair-ba"))})
                Shots.Add({TEXT("sort"), View, Case});
    }

    bool Update() override
    {
        if (ShotIndex == Shots.Num())
            return Finish();
        if (LastFrame == GFrameCounter)
            return false;
        LastFrame = GFrameCounter;
        const FShot& Shot = Shots[ShotIndex];
        if (Tick == 0 && !Setup(Shot))
            return Fail(TEXT("Failed to load or configure isolated fixture"));
        if (Tick >= 8 && Shot.Domain == TEXT("sort") && Shot.Unit == TEXT("swept"))
        {
            const FVector Pos(8.0 * (Tick - 8) - 12.0, 0, 100);
            Capture->SetActorLocationAndRotation(Pos, (-Pos).Rotation());
        }

        const double Start = FPlatformTime::Seconds();
        auto* Component = Capture->GetCaptureComponent2D();
        Component->CaptureScene();
        FlushRenderingCommands();
        if (Tick >= 8)
        {
            FImage Image;
            if (!FImageUtils::GetRenderTargetImage(Component->TextureTarget, Image))
                return Fail(TEXT("Failed native linear readback"));
            const double WallMs = (FPlatformTime::Seconds() - Start) * 1000.;
            const FString File = FString::Printf(TEXT("%s_%s_%s_%s_%02d.exr"),
                *Profile, *Shot.Domain, *Shot.Unit, *Shot.Case, Tick - 8);
            if (FPaths::FileExists(Root / File)
                || !FImageUtils::SaveImageByExtension(*(Root / File), Image))
                return Fail(TEXT("Refused overwrite or could not save EXR"));
            const TSharedRef<FJsonObject> Frame = MakeShared<FJsonObject>();
            Frame->SetStringField(TEXT("domain"), Shot.Domain);
            Frame->SetStringField(TEXT("profile"), Profile);
            Frame->SetStringField(TEXT("unit"), Shot.Unit);
            Frame->SetStringField(TEXT("case"), Shot.Case);
            Frame->SetStringField(TEXT("file"), File);
            Frame->SetNumberField(TEXT("sample"), Tick - 8);
            Frame->SetNumberField(TEXT("engine_frame"), static_cast<double>(GFrameCounter));
            const auto Camera = TransformReceipt(*Capture);
            Camera->SetStringField(TEXT("projection"), Component->ProjectionType == ECameraProjectionMode::Orthographic
                ? TEXT("orthographic") : TEXT("perspective"));
            Camera->SetNumberField(TEXT("ortho_width_cm"), Component->OrthoWidth);
            Camera->SetNumberField(TEXT("fov_deg"), Component->FOVAngle);
            Camera->SetNumberField(TEXT("width"), Component->TextureTarget->SizeX);
            Camera->SetNumberField(TEXT("height"), Component->TextureTarget->SizeY);
            Frame->SetObjectField(TEXT("camera"), Camera);
            if (!RecordSceneActors())
                return Fail(TEXT("Missing current scene actors"));
            Frame->SetArrayField(TEXT("scene_actors"), SceneActors);
            // Show flag readback is not proof that this capture executes the TAA pass.
            Frame->SetBoolField(TEXT("taa_show_flag"), Component->ShowFlags.TemporalAA);
            Frame->SetStringField(TEXT("taa_pass"), TEXT("not_instrumented"));
            Frame->SetNumberField(TEXT("capture_and_readback_wall_ms"), WallMs);
            Frames.Add(MakeShared<FJsonValueObject>(Frame));
        }
        if (++Tick == 12)
        {
            Capture->Destroy();
            Capture = nullptr;
            ++ShotIndex;
            Tick = 0;
        }
        return false;
    }

private:
    bool Fail(const TCHAR* Error)
    {
        Test->AddError(FString::Printf(TEXT("ShadowSort/%s case %d: %s"), *Profile, ShotIndex, Error));
        return true;
    }

    bool Setup(const FShot& Shot)
    {
        return Shot.Domain == TEXT("look") ? SetupLook(Shot) : SetupSort(Shot);
    }

    bool RecordSceneActors()
    {
        SceneActors.Reset();
        UWorld* W = Capture->GetWorld();
        for (TActorIterator<AStaticMeshActor> It(W); It; ++It)
        {
            const auto* Mesh = It->GetStaticMeshComponent();
            const auto Actor = TransformReceipt(**It);
            Actor->SetStringField(TEXT("label"), It->GetActorLabel());
            Actor->SetStringField(TEXT("kind"), TEXT("mesh"));
            Actor->SetStringField(TEXT("mesh"), GetPathNameSafe(Mesh->GetStaticMesh()));
            Actor->SetBoolField(TEXT("hidden"), It->IsHidden());
            Actor->SetBoolField(TEXT("cast_shadow"), Mesh->CastShadow);
            Actor->SetNumberField(TEXT("sort_priority"), Mesh->TranslucencySortPriority);
            TArray<TSharedPtr<FJsonValue>> Materials;
            for (int32 I = 0; I < Mesh->GetNumMaterials(); ++I)
                Materials.Add(MakeShared<FJsonValueString>(GetPathNameSafe(Mesh->GetMaterial(I))));
            Actor->SetArrayField(TEXT("materials"), Materials);
            SceneActors.Add(MakeShared<FJsonValueObject>(Actor));
        }
        for (TActorIterator<ALight> It(W); It; ++It)
        {
            const auto Actor = TransformReceipt(**It);
            Actor->SetStringField(TEXT("label"), It->GetActorLabel());
            Actor->SetStringField(TEXT("kind"), TEXT("light"));
            SceneActors.Add(MakeShared<FJsonValueObject>(Actor));
        }
        return !SceneActors.IsEmpty();
    }

    void InitializeCapture(int32 X, int32 Y)
    {
        auto* C = Capture->GetCaptureComponent2D();
        C->CaptureSource = SCS_SceneColorHDR; // no display transfer/tonemapping.
        C->bCaptureEveryFrame = false;
        C->bCaptureOnMovement = false;
        C->bAlwaysPersistRenderingState = true;
        C->PostProcessBlendWeight = 1;
        auto& PP = C->PostProcessSettings;
        PP.bOverride_AutoExposureMethod = true;
        PP.AutoExposureMethod = EAutoExposureMethod::AEM_Manual;
        PP.bOverride_AutoExposureBias = true;
        PP.AutoExposureBias = 0;
        PP.bOverride_AutoExposureApplyPhysicalCameraExposure = true;
        PP.AutoExposureApplyPhysicalCameraExposure = false;
        PP.bOverride_DynamicGlobalIlluminationMethod = true;
        PP.DynamicGlobalIlluminationMethod = EDynamicGlobalIlluminationMethod::None;
        PP.bOverride_ReflectionMethod = true;
        PP.ReflectionMethod = EReflectionMethod::None;
        auto* RT = NewObject<UTextureRenderTarget2D>(Capture);
        RT->ClearColor = FLinearColor::Black;
        RT->InitCustomFormat(X, Y, PF_FloatRGBA, true);
        RT->UpdateResourceImmediate(true);
        C->TextureTarget = RT;
    }

    bool SetupLook(const FShot& Shot)
    {
        const FString Package = TEXT("/Game/RSLookdev/final/") + Shot.Unit + TEXT("/Lookdev");
        const FString Map = FPackageName::LongPackageNameToFilename(Package, FPackageName::GetMapPackageExtension());
        if (!FPaths::FileExists(Map) || !FEditorFileUtils::LoadMap(Map, true, false))
            return false;
        UWorld* W = GEditor->GetEditorWorldContext().World();
        if (!W)
            return false;
        ASceneCapture2D* Original = nullptr;
        int32 Garments = 0, Props = 0;
        for (TActorIterator<ASceneCapture2D> It(W); It; ++It)
        {
            if (Original)
                return false;
            Original = *It;
        }
        for (TActorIterator<AStaticMeshActor> It(W); It; ++It)
        {
            const FString Label = It->GetActorLabel();
            if (Label == TEXT("Reachin native garment with shared display pose: baseline"))
            {
                It->SetActorHiddenInGame(!Shot.bSocks);
                ++Garments;
            }
            else if (Label == TEXT("Reachin native garment with shared display pose: mat"))
                It->SetActorHiddenInGame(true);
            else if (Label.Contains(TEXT("skirt")) || Label.Contains(TEXT("hem")))
            {
                It->GetStaticMeshComponent()->SetCastShadow(Shot.bShadow);
                ++Props;
            }
        }
        if (!Original || Garments != 1 || Props == 0)
            return false;
        auto* Source = Original->GetCaptureComponent2D();
        Source->bCaptureEveryFrame = false;
        Source->bCaptureOnMovement = false;
        Capture = W->SpawnActor<ASceneCapture2D>(Original->GetActorLocation(), Original->GetActorRotation());
        if (!Capture)
            return false;
        Capture->SetActorScale3D(Original->GetActorScale3D());
        auto* C = Capture->GetCaptureComponent2D();
        C->PostProcessSettings = Source->PostProcessSettings;
        C->ProjectionType = Source->ProjectionType;
        C->OrthoWidth = Source->OrthoWidth;
        C->FOVAngle = Source->FOVAngle;
        C->bAutoCalculateOrthoPlanes = Source->bAutoCalculateOrthoPlanes;
        const bool bMist = Shot.Unit == TEXT("mist");
        InitializeCapture(bMist ? 790 : 792, bMist ? 856 : 1000);
        return true;
    }

    static UMaterialInterface* SockMaterial(const FString& Unit)
    {
        const FString Base = TEXT("/Game/RSLookdev/final/") + Unit + TEXT("/Native_baseline.Native_baseline");
        UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, *Base);
        return Mesh && Mesh->GetStaticMaterials().Num() == 1
            ? Mesh->GetStaticMaterials()[0].MaterialInterface.Get() : nullptr;
    }

    bool SetupSort(const FShot& Shot)
    {
        UWorld* W = FAutomationEditorCommonUtils::CreateNewMap();
        UStaticMesh* Plane = LoadObject<UStaticMesh>(nullptr, TEXT("/Engine/BasicShapes/Plane.Plane"));
        UMaterialInterface* Near = SockMaterial(TEXT("charcoal"));
        UMaterialInterface* Far = SockMaterial(TEXT("mist"));
        if (!W || !Plane || !Near || !Far || Near == Far)
            return false;
        auto AddPlane = [&](const TCHAR* Label, float Z, UMaterialInterface* Material)
        {
            auto* Actor = W->SpawnActor<AStaticMeshActor>(FVector(0, 0, Z), FRotator::ZeroRotator);
            if (!Actor)
                return false;
            Actor->SetActorLabel(Label);
            auto* Mesh = Actor->GetStaticMeshComponent();
            Mesh->SetMobility(EComponentMobility::Movable);
            Mesh->SetStaticMesh(Plane);
            if (Material)
                Mesh->SetMaterial(0, Material);
            Mesh->SetCastShadow(false);
            Mesh->SetTranslucentSortPriority(0);
            Mesh->SetCollisionEnabled(ECollisionEnabled::NoCollision);
            return true;
        };
        if (!AddPlane(TEXT("coupon-backdrop"), -12, UMaterial::GetDefaultMaterial(MD_Surface)))
            return false;
        const bool bNear = Shot.Case == TEXT("near") || Shot.Case.StartsWith(TEXT("pair-"));
        const bool bFar = Shot.Case == TEXT("far") || Shot.Case.StartsWith(TEXT("pair-"));
        if (Shot.Case == TEXT("pair-ba"))
        {
            if (!AddPlane(TEXT("coupon-far"), 0, Far) || !AddPlane(TEXT("coupon-near"), 6, Near))
                return false;
        }
        else
        {
            if ((bNear && !AddPlane(TEXT("coupon-near"), 6, Near)) || (bFar && !AddPlane(TEXT("coupon-far"), 0, Far)))
                return false;
        }
        auto* Light = W->SpawnActor<ADirectionalLight>(FVector(0, 0, 60), FRotator(-60, 20, 0));
        if (!Light)
            return false;
        Light->SetActorLabel(TEXT("coupon-light"));
        const FVector Pos(0, 0, 100);
        Capture = W->SpawnActor<ASceneCapture2D>(Pos, (-Pos).Rotation());
        if (!Capture)
            return false;
        auto* C = Capture->GetCaptureComponent2D();
        C->ProjectionType = ECameraProjectionMode::Orthographic;
        C->OrthoWidth = 124;
        C->bAutoCalculateOrthoPlanes = false;
        InitializeCapture(256, 256);
        return true;
    }

    bool Finish()
    {
        auto* Manager = &IConsoleManager::Get();
        const auto* VSM = Manager->FindConsoleVariable(TEXT("r.Shadow.Virtual.Enable"));
        const auto* AA = Manager->FindConsoleVariable(TEXT("r.AntiAliasingMethod"));
        if (!VSM || !AA)
            return Fail(TEXT("Cannot read effective profile CVar"));
        const TSharedRef<FJsonObject> Receipt = MakeShared<FJsonObject>();
        const TSharedRef<FJsonObject> Settings = MakeShared<FJsonObject>();
        const TSharedRef<FJsonObject> Profiles = MakeShared<FJsonObject>();
        Settings->SetNumberField(TEXT("vsm"), VSM->GetInt());
        Settings->SetNumberField(TEXT("aa"), AA->GetInt());
        Settings->SetStringField(TEXT("exposure"), TEXT("manual_fixed"));
        // CVar readback below checks requests, not that this capture path runs a TAA pass.
        Settings->SetStringField(TEXT("rhi"), TEXT("D3D12_SM6"));
        Settings->SetStringField(TEXT("adapter_name"), GRHIAdapterName);
        Settings->SetNumberField(TEXT("adapter_pci_vendor"), GRHIVendorId);
        Settings->SetBoolField(TEXT("hardware_adapter"), KnownHardwareVendor());
        Settings->SetStringField(TEXT("hardware_evidence"), TEXT("actual_RHI_PCI_vendor_classification"));
        Settings->SetStringField(TEXT("inputs_sha256"), Arg(TEXT("ReachinInputIdentity=")));
        Settings->SetStringField(TEXT("taa_pass"), TEXT("not_instrumented"));
        Profiles->SetObjectField(Profile, Settings);
        Receipt->SetObjectField(TEXT("profiles"), Profiles);
        Receipt->SetStringField(TEXT("schema"), TEXT("reachin-ue-shadow-sort-v1"));
        Receipt->SetStringField(TEXT("capture"), TEXT("SCS_SceneColorHDR"));
        Receipt->SetArrayField(TEXT("frames"), Frames);
        FString Text;
        const auto Writer = TJsonWriterFactory<>::Create(&Text);
        const FString Path = Root / (Profile + TEXT(".json"));
        if (!FJsonSerializer::Serialize(Receipt, Writer) || FPaths::FileExists(Path)
            || !FFileHelper::SaveStringToFile(Text, *Path))
            return Fail(TEXT("Refused overwrite or failed writing receipt"));
        return true;
    }

    FAutomationTestBase* Test = nullptr;
    FString Root, Profile;
    ASceneCapture2D* Capture = nullptr; // owned by the current disposable editor world
    TArray<FShot> Shots;
    TArray<TSharedPtr<FJsonValue>> Frames, SceneActors;
    int32 ShotIndex = 0, Tick = 0;
    uint64 LastFrame = 0;
};
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinShadowSortQA, "ReachinStockings.Lookdev.ShadowSort101",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinShadowSortQA::RunTest(const FString&)
{
    const FString Root = Arg(TEXT("ReachinShadowOutput="));
    const FString Profile = Arg(TEXT("ReachinShadowProfile="));
    const int32 ExpectedAA = Profile == TEXT("noaa") ? 0 : 2;
    const int32 ExpectedVSM = Profile == TEXT("novsm") ? 0 : 1;
    auto& Manager = IConsoleManager::Get();
    const auto* VSM = Manager.FindConsoleVariable(TEXT("r.Shadow.Virtual.Enable"));
    const auto* AA = Manager.FindConsoleVariable(TEXT("r.AntiAliasingMethod"));
    if (!GDynamicRHI || FString(GDynamicRHI->GetName()) != TEXT("D3D12")
        || GMaxRHIFeatureLevel != ERHIFeatureLevel::SM6 || !KnownHardwareVendor()
        || GRHIAdapterName.IsEmpty() || Arg(TEXT("ReachinInputIdentity=")).Len() != 64 || Root.IsEmpty() || !FPaths::DirectoryExists(Root)
        || (Profile != TEXT("base") && Profile != TEXT("novsm") && Profile != TEXT("noaa"))
        || !VSM || !AA || VSM->GetInt() != ExpectedVSM || AA->GetInt() != ExpectedAA
        || !FParse::Param(FCommandLine::Get(), TEXT("d3d12"))
        || !FParse::Param(FCommandLine::Get(), TEXT("sm6")))
    {
        AddError(TEXT("Specify isolated output and verified base/noaa/novsm process CVars; requires DX12 + SM6"));
        return false;
    }
    ADD_LATENT_AUTOMATION_COMMAND(FShadowSortRun(this, Root, Profile));
    return true;
}
#endif
