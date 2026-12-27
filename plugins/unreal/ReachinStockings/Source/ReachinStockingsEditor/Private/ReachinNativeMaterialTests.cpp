#include "ReachinNativeMaterial.h"
#include "ReachinCore.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Engine/Texture2D.h"
#include "Materials/Material.h"
#include "Materials/MaterialFunction.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Materials/MaterialExpressionCustom.h"
#include "Materials/MaterialExpressionMaterialFunctionCall.h"
#include "Editor.h"
#include "Engine/TextureRenderTarget2D.h"
#include "Kismet/KismetRenderingLibrary.h"
#include "MaterialEditingLibrary.h"
#include "MaterialShared.h"
#include "Materials/MaterialInstanceDynamic.h"
#include "Materials/MaterialExpressionConstant.h"
#include "Materials/MaterialExpressionConstant2Vector.h"
#include "Materials/MaterialExpressionScalarParameter.h"
#include "Materials/MaterialExpressionTextureSampleParameter2D.h"
#include "Materials/MaterialExpressionFunctionInput.h"
#include "Materials/MaterialExpressionSubtract.h"
#include "Materials/MaterialExpressionLinearInterpolate.h"
#include "RenderUtils.h"
#include "RenderingThread.h"
#include "RHI.h"
#include "UnrealClient.h"
#include "Misc/AutomationTest.h"
#include "UObject/StrongObjectPtr.h"

namespace Reachin
{
namespace
{
    ReachinOpenPbrSurface Surface()
    {
        ReachinOpenPbrSurface S{};
        S.base_weight=1;
        S.base_color[0]=.10f; S.base_color[1]=.11f; S.base_color[2]=.12f;
        S.base_diffuse_roughness=.4f;
        S.specular_weight=1;
        S.specular_color[0]=S.specular_color[1]=S.specular_color[2]=1;
        S.specular_roughness=.345f;
        S.specular_roughness_anisotropy=.2f;
        S.specular_ior=1.54f;
        S.coat_weight=.1f;
        S.coat_color[0]=S.coat_color[1]=S.coat_color[2]=1;
        S.coat_roughness=.25f;
        S.coat_ior=1.5f;
        S.coat_darkening=.5f;
        S.fuzz_weight=.2f;
        S.fuzz_color[0]=.75f; S.fuzz_color[1]=.8f; S.fuzz_color[2]=.9f;
        S.fuzz_roughness=.6f;
        S.geometry_thin_walled=1;
        S.geometry_opacity=.42f;
        S.stocking_ext.fresnel_beta=1.05f;
        return S;
    }

    bool SkinTransmissionMatches(const FLinearColor& Sample, float Expected,
                                 const TOptional<FLinearColor>& Opaque)
    {
        if (!FMath::IsFinite(Expected) || Expected < 0.f || Expected > 1.f)
            return false;
        // A 0.015 absolute-only tolerance hides all of the 3/255 signal.
        const float Tolerance = Expected == 0.f ? .002f : FMath::Min(.015f, .25f * Expected);
        const FLinearColor Dark = Opaque.IsSet() ? Opaque.GetValue() : FLinearColor::Black;
        const auto Matches = [&](float Value, float DarkValue)
        {
            return FMath::IsFinite(Value) && FMath::IsNearlyEqual(Value, Expected, Tolerance) &&
                (Expected == 0.f || Expected == 1.f ||
                 (Opaque.IsSet() && Value - DarkValue >= .5f * Expected));
        };
        return Matches(Sample.R, Dark.R) && Matches(Sample.G, Dark.G) && Matches(Sample.B, Dark.B);
    }

    bool GrazingOpaqueMatches(const FLinearColor& Sample)
    {
        const auto NearZero = [](float Value) {
            return FMath::IsFinite(Value) && FMath::Abs(Value) <= .002f;
        };
        return NearZero(Sample.R) && NearZero(Sample.G) && NearZero(Sample.B);
    }

    bool GrazingWeakTransmissionMatches(const FLinearColor& Sample, float Expected,
                                        const TOptional<FLinearColor>& Opaque)
    {
        if (!FMath::IsFinite(Expected) || Expected <= 0.f || !Opaque.IsSet() ||
            !GrazingOpaqueMatches(Opaque.GetValue()))
            return false;
        const float Limit = FMath::Min(.015f, .25f * Expected);
        const float MinContrast = .5f * Expected;
        const auto Matches = [&](float Value, float Dark) {
            return FMath::IsFinite(Value) && FMath::Abs(Value - Expected) <= Limit &&
                Value - Dark >= MinContrast;
        };
        const FLinearColor& Dark = Opaque.GetValue();
        return Matches(Sample.R, Dark.R) && Matches(Sample.G, Dark.G) && Matches(Sample.B, Dark.B);
    }

    FNativeImage Image(uint8 R,uint8 G,uint8 B,uint8 A,bool bSRGB)
    {
        FNativeImage I;
        I.Width=I.Height=512; I.bSRGB=bSRGB;
        I.BGRA.SetNumUninitialized(512*512*4);
        for(int32 j=0;j<512*512;++j)
        {
            I.BGRA[j*4]=B; I.BGRA[j*4+1]=G; I.BGRA[j*4+2]=R; I.BGRA[j*4+3]=A;
        }
        // Distinct top-right/last-row marker catches row flipping.
        I.BGRA.Last(3)=77;
        return I;
    }
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMaterialPayloadTest,
    "ReachinStockings.Material.PayloadAndOptics",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinMaterialPayloadTest::RunTest(const FString&)
{
    {
        // Portable controls for the exact predicate used by the native GPU probes.
        const TOptional<FLinearColor> Dark(FLinearColor(0.f, 0.f, 0.f));
        constexpr float ThinSignal = 3.f / 255.f;
        const FLinearColor NearOpaque(ThinSignal, ThinSignal, ThinSignal);
        TestTrue(TEXT("#232 preserves detectable near-black transmission"),
            SkinTransmissionMatches(NearOpaque, ThinSignal, Dark));
        TestFalse(TEXT("#232 rejects one channel collapsed to opaque"),
            SkinTransmissionMatches(FLinearColor(ThinSignal, 0.f, ThinSignal), ThinSignal, Dark));
        TestFalse(TEXT("#232 rejects near-black 100D used as the opaque control"),
            SkinTransmissionMatches(NearOpaque, 0.f, {}));
        const FLinearColor Low(.001f, .001f, .001f);
        TestFalse(TEXT("#232 rejects a positive reading indistinguishable from measured opaque"),
            SkinTransmissionMatches(Low, .001f, TOptional<FLinearColor>(Low)));
    }

    constexpr float WeakSignal = 3.f / 255.f;
    constexpr float StretchedSignal = 39.f / 255.f;
    const TOptional<FLinearColor> Dark(FLinearColor::Black);
    const FLinearColor Signal(WeakSignal, WeakSignal, WeakSignal);
    TestTrue(TEXT("#100 preserves nonzero 100D grazing transmission"),
        GrazingWeakTransmissionMatches(Signal, WeakSignal, Dark));
    TestTrue(TEXT("#100 preserves stretched 100D grazing transmission"),
        GrazingWeakTransmissionMatches(FLinearColor(StretchedSignal, StretchedSignal, StretchedSignal),
            StretchedSignal, Dark));
    TestFalse(TEXT("#100 rejects all-zero grazing transmission"),
        GrazingWeakTransmissionMatches(FLinearColor::Black, WeakSignal, Dark));
    TestFalse(TEXT("#100 rejects a single collapsed grazing channel"),
        GrazingWeakTransmissionMatches(FLinearColor(WeakSignal, 0.f, WeakSignal), WeakSignal, Dark));
    TestFalse(TEXT("#100 grazing requires a measured opaque control"),
        GrazingWeakTransmissionMatches(Signal, WeakSignal, {}));
    TestFalse(TEXT("#100 rejects 100D transmission as an opaque control"),
        GrazingOpaqueMatches(Signal));
    const FLinearColor Low(.001f, .001f, .001f);
    TestFalse(TEXT("#100 rejects positive gain indistinguishable from measured opaque"),
        GrazingWeakTransmissionMatches(Low, .001f, TOptional<FLinearColor>(Low)));

    ReachinAssetsInfo Info{};
    Info.texture_resolution=2;
    static const uint8 RGBA[]{11,22,33,44, 55,66,77,88, 99,111,123,135, 147,159,171,183};
    auto Read = [&](uint32 Kind, ReachinImageView& V, FString&) -> int32
    {
        if (Kind==REACHIN_TEXTURE_OPTICS_V1) return REACHIN_STATUS_NOT_AVAILABLE;
        V.width=V.height=2; V.channels=4; V.data=RGBA; V.byte_len=sizeof(RGBA);
        V.color_space=Kind==REACHIN_TEXTURE_BASE_COLOR ?
            REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A : REACHIN_COLORSPACE_LINEAR;
        return REACHIN_STATUS_OK;
    };
    FNativeMaterialPayload P;
    FString Error;
    if (!TestTrue(TEXT("Owned capture"),CaptureNativeMaterial(Info,Surface(),true,Read,P,Error)))
    {
        AddError(Error); return false;
    }
    if (!TestTrue(TEXT("Base, normal and ORM available"), P.BaseColor && P.Normal && P.ORM))
        return false;
    TestTrue(TEXT("Base sRGB / straight alpha"),P.BaseColor->bSRGB);
    TestFalse(TEXT("Normal linear"),P.Normal->bSRGB);
    TestFalse(TEXT("ORM linear"),P.ORM->bSRGB);
    TestFalse(TEXT("No fake Optics data when absent"),P.Optics.IsSet());
    TestTrue(TEXT("RGBA->BGRA, top-left and bottom-right unchanged"),
        P.BaseColor->BGRA[0]==33 && P.BaseColor->BGRA[1]==22 &&
        P.BaseColor->BGRA[2]==11 && P.BaseColor->BGRA[3]==44 &&
        P.BaseColor->BGRA[12]==171 && P.BaseColor->BGRA[13]==159 &&
        P.BaseColor->BGRA[14]==147 && P.BaseColor->BGRA[15]==183);
    TestEqual(TEXT("GL macro normal green flips exactly once"),P.Normal->BGRA[1],uint8(233));
    Info.result_flags=REACHIN_RESULT_NORMAL_DX;
    TestTrue(TEXT("DX capture"),CaptureNativeMaterial(Info,Surface(),true,Read,P,Error));
    TestEqual(TEXT("DX macro normal green not flipped"),P.Normal->BGRA[1],uint8(22));
    TestTrue(TEXT("No tangent capture"),CaptureNativeMaterial(Info,Surface(),false,Read,P,Error));
    TestFalse(TEXT("No texture normal without valid tangents"),P.Normal.IsSet());
    Info.result_flags |= REACHIN_RESULT_HAS_OPTICS_V1;
    Info.optics_v1_width=Info.optics_v1_height=2;
    TestTrue(TEXT("Missing Optics -> fallback"),CaptureNativeMaterial(Info,Surface(),true,Read,P,Error));
    TestFalse(TEXT("Missing Optics remains absent"),P.Optics.IsSet());
    auto ReadBadOptics=[&](uint32 Kind,ReachinImageView& V,FString& E)->int32
    {
        if(Kind!=REACHIN_TEXTURE_OPTICS_V1) return Read(Kind,V,E);
        V.width=V.height=2; V.channels=3; V.color_space=REACHIN_COLORSPACE_LINEAR;
        V.data=RGBA; V.byte_len=12;
        return REACHIN_STATUS_OK;
    };
    TestTrue(TEXT("Invalid dimensions -> fallback"),CaptureNativeMaterial(Info,Surface(),true,ReadBadOptics,P,Error));
    TestFalse(TEXT("Invalid Optics is not loaded"),P.Optics.IsSet());


    // Real stride metadata for Optics V1 RGB, and independent base-alpha
    // fallback when no BaseColor is available. The native graph receives
    // malformed per-texel values unchanged (it guards them at sampling).
    Info.texture_resolution=256;
    Info.optics_v1_width=Info.optics_v1_height=256;
    TArray<uint8> RawOptics;
    RawOptics.SetNumZeroed(256*256*3);
    RawOptics[0]=121; RawOptics[1]=66; RawOptics[2]=0;
    RawOptics.Last(2)=230; RawOptics.Last(1)=240; RawOptics.Last()=10;
    auto ReadOptics=[&](uint32 Kind, ReachinImageView& V,FString&)->int32
    {
        if(Kind!=REACHIN_TEXTURE_OPTICS_V1) return REACHIN_STATUS_NOT_AVAILABLE;
        V.width=V.height=256; V.channels=3; V.color_space=REACHIN_COLORSPACE_LINEAR;
        V.data=RawOptics.GetData(); V.byte_len=RawOptics.Num();
        return REACHIN_STATUS_OK;
    };
    TestTrue(TEXT("Valid Optics metadata"),CaptureNativeMaterial(Info,Surface(),false,ReadOptics,P,Error));
    if(!TestTrue(TEXT("Optics present"),P.Optics.IsSet())) return false;
    TestFalse(TEXT("Optics channels linear"),P.Optics->bSRGB);
    TestTrue(TEXT("RGB->BGRA; malformed sample retained for runtime fallback"),
        P.Optics->BGRA[0]==0 && P.Optics->BGRA[1]==66 && P.Optics->BGRA[2]==121 &&
        P.Optics->BGRA[3]==255 && P.Optics->BGRA.Last(3)==10 &&
        P.Optics->BGRA.Last(2)==240 && P.Optics->BGRA.Last(1)==230);
    TestFalse(TEXT("No phantom base map"),P.BaseColor.IsSet());
    ReachinOpenPbrSurface BadBeta=Surface();
    BadBeta.stocking_ext.fresnel_beta=-1;
    TestTrue(TEXT("Invalid beta descriptor -> fallback"),CaptureNativeMaterial(Info,BadBeta,false,ReadOptics,P,Error));
    TestFalse(TEXT("Invalid beta rejected"),P.Optics.IsSet());

    for(int32 Fault=0;Fault<3;++Fault)
    {
        auto Malformed=[&](uint32 Kind,ReachinImageView& V,FString& E)->int32
        {
            int32 Status=ReadOptics(Kind,V,E);
            if(Status==REACHIN_STATUS_OK)
            {
                if(Fault==0) --V.byte_len;
                if(Fault==1) V.channels=4;
                if(Fault==2) V.color_space=REACHIN_COLORSPACE_SRGB_RGB_LINEAR_A;
            }
            return Status;
        };
        TestTrue(TEXT("Malformed Optics descriptor returns fallback"),CaptureNativeMaterial(Info,Surface(),false,Malformed,P,Error));
        TestFalse(TEXT("Malformed Optics not published"),P.Optics.IsSet());
    }
    TestTrue(TEXT("Restore valid payload"),CaptureNativeMaterial(Info,Surface(),false,ReadOptics,P,Error));
    auto HardFailure=[](uint32,ReachinImageView&,FString& E)->int32
    {
        E=TEXT("injected ABI failure");return -1;
    };
    TestFalse(TEXT("Hard ABI failure is not optional absence"),CaptureNativeMaterial(Info,Surface(),false,HardFailure,P,Error));
    TestTrue(TEXT("Prior payload untouched on hard failure"),P.Optics && P.Optics->BGRA[2]==121 &&
        Error.Contains(TEXT("injected ABI failure")));

    // Three frozen black #60/#62 anchors; actual shader measurement required.
    const FVector3f RGB(121.0f/255,66.0f/255,0);
    for (const auto& Pair : { TPair<float,float>(1.0f,.21568626165f),
              TPair<float,float>(.5f,.33924150467f),
              TPair<float,float>(.2588190451f,.43577986956f) })
    {
        const float Op=NativeOpacityReference(RGB,.42f,Pair.Key,1.05f);
        TestTrue(TEXT("Frozen angle vs shared reference"),
            FMath::IsNearlyEqual(Op,Pair.Value,2e-6f));
    }
    TestEqual(TEXT("Missing -> baked alpha"),
        NativeOpacityReference({},.42f,1,.45f),.42f);
    TestEqual(TEXT("Invalid partition -> baked alpha"),
        NativeOpacityReference(FVector3f(.9f,.6f,.8f),.42f,.5f,.45f),.42f);
    TestEqual(TEXT("G > R -> baked alpha"),
        NativeOpacityReference(FVector3f(.2f,.4f,.0f),.42f,.5f,.45f),.42f);
    TestEqual(TEXT("Negative beta -> baked alpha"),
        NativeOpacityReference(RGB,.42f,.5f,-1),.42f);
    TestEqual(TEXT("Fixed override R=0"),
        NativeOpacityReference(FVector3f(0,0,.4f),.42f,.05f,.45f),.4f);
    return true;
}


bool VerifyNativeOpticsCoupon(FAutomationTestBase& Test, UMaterialFunction* Function,
    UTexture2D* Optics, UTexture2D* Base, UTexture2D* ORM, const FNativeMaterialPayload& Payload, const FString& Recipe)
{
    // Actual GPU material function at the frozen #60 texel center.
    // Explicit cosine on an unlit opaque coupon isolates angular math from
    // native scene lighting and sorting; main graph independently compiles
    // its real geometric-normal/view dot product.
    UWorld* World=GEditor ? GEditor->GetEditorWorldContext().World() : nullptr;
    if(!World || !Function || !Optics || !Base || !ORM)
    {
        Test.AddError(TEXT("No rendering editor world or coupon texture")); return false;
    }
    constexpr int32 X=223, Y=405, Resolution=512;
    const FNativeImage& ImageData=Payload.Optics.GetValue();
    const int32 Offset=4*(Y*Resolution+X);
    if(ImageData.Width!=Resolution || ImageData.BGRA[Offset+2]!=121 ||
       ImageData.BGRA[Offset+1]!=66 || ImageData.BGRA[Offset]!=0 ||
       Payload.BaseColor->BGRA[Offset+3]!=55)
    {
        Test.AddError(TEXT("Frozen UE top-left texture pixel differs from #60")); return false;
    }

    TStrongObjectPtr<UMaterial> Coupon(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    Coupon->SetShadingModel(MSM_Unlit);
    Coupon->BlendMode=BLEND_Opaque;
    auto New=[&](TSubclassOf<UMaterialExpression> Class)->UMaterialExpression*
    {
        return UMaterialEditingLibrary::CreateMaterialExpressionEx(Coupon.Get(),nullptr,Class,nullptr,0,0,false);
    };
    auto* UV=Cast<UMaterialExpressionConstant2Vector>(New(UMaterialExpressionConstant2Vector::StaticClass()));
    auto* Opt=Cast<UMaterialExpressionTextureSampleParameter2D>(New(UMaterialExpressionTextureSampleParameter2D::StaticClass()));
    auto* Color=Cast<UMaterialExpressionTextureSampleParameter2D>(New(UMaterialExpressionTextureSampleParameter2D::StaticClass()));
    auto* Cos=Cast<UMaterialExpressionScalarParameter>(New(UMaterialExpressionScalarParameter::StaticClass()));
    auto* Beta=Cast<UMaterialExpressionConstant>(New(UMaterialExpressionConstant::StaticClass()));
    auto* One=Cast<UMaterialExpressionConstant>(New(UMaterialExpressionConstant::StaticClass()));
    auto* Func=Cast<UMaterialExpressionMaterialFunctionCall>(New(UMaterialExpressionMaterialFunctionCall::StaticClass()));
    auto* ToT=Cast<UMaterialExpressionSubtract>(New(UMaterialExpressionSubtract::StaticClass()));
    auto* OrmSample=Cast<UMaterialExpressionTextureSampleParameter2D>(New(UMaterialExpressionTextureSampleParameter2D::StaticClass()));
    auto* Mode=Cast<UMaterialExpressionScalarParameter>(New(UMaterialExpressionScalarParameter::StaticClass()));
    auto* Select=Cast<UMaterialExpressionLinearInterpolate>(New(UMaterialExpressionLinearInterpolate::StaticClass()));
    if(!UV||!Opt||!Color||!Cos||!Beta||!One||!Func||!ToT||!OrmSample||!Mode||!Select||!Func->SetMaterialFunction(Function))
    {
        Test.AddError(TEXT("Could not create optical test graph"));return false;
    }
    UV->R=(X+.5f)/Resolution; UV->G=(Y+.5f)/Resolution;
    Opt->ParameterName=FName(TEXT("ProbeOptics"));Opt->Texture=Optics;Opt->SamplerType=SAMPLERTYPE_LinearColor;
    Color->ParameterName=FName(TEXT("ProbeBase"));Color->Texture=Base;Color->SamplerType=SAMPLERTYPE_Color;
    Opt->Coordinates.Connect(0,UV);Color->Coordinates.Connect(0,UV);
    OrmSample->ParameterName=FName(TEXT("ProbeORM"));OrmSample->Texture=ORM;OrmSample->SamplerType=SAMPLERTYPE_LinearColor;
    OrmSample->Coordinates.Connect(0,UV);Mode->ParameterName=FName(TEXT("ProbeMode"));Mode->DefaultValue=0;
    Cos->ParameterName=FName(TEXT("ProbeCosine"));Cos->DefaultValue=1;
    Beta->R=Payload.Surface.stocking_ext.fresnel_beta;One->R=1;
    int32 Connected=0;
    for(FFunctionExpressionInput& Pin:Func->FunctionInputs)
    {
        if(!Pin.ExpressionInput)continue;
        const FName Name=Pin.ExpressionInput->InputName;
        if(Name==FName(TEXT("OpticsRGB")))Pin.Input.Connect(0,Opt);
        else if(Name==FName(TEXT("BakedAlpha")))Pin.Input.Connect(4,Color);
        else if(Name==FName(TEXT("GeometryNdotV")))Pin.Input.Connect(0,Cos);
        else if(Name==FName(TEXT("FresnelBeta")))Pin.Input.Connect(0,Beta);
        else continue;
        ++Connected;
    }
    if(Connected!=4){Test.AddError(TEXT("Native optical function pin contract mismatch"));return false;}
    ToT->A.Connect(0,One);ToT->B.Connect(0,Func);
    Select->A.Connect(0,ToT);Select->B.Connect(2,OrmSample);Select->Alpha.Connect(0,Mode);
    Coupon->GetEditorOnlyData()->EmissiveColor.Connect(0,Select);
    const TArray<FString> Errors=UMaterialEditingLibrary::RecompileMaterial(Coupon.Get());
    FMaterialResource* Res=Coupon->GetMaterialResource(GMaxRHIShaderPlatform);
    if(!Errors.IsEmpty()||!Res||!Res->GetGameThreadShaderMap()||!Res->IsGameThreadShaderMapComplete())
    {
        Test.AddError(TEXT("Native optical coupon shader failed: ")+FString::Join(Errors,TEXT("\n")));return false;
    }
    TStrongObjectPtr<UMaterialInstanceDynamic> MID(UMaterialInstanceDynamic::Create(Coupon.Get(),GetTransientPackage()));
    TStrongObjectPtr<UTextureRenderTarget2D> Target(NewObject<UTextureRenderTarget2D>(GetTransientPackage(),NAME_None,RF_Transient));
    Target->ClearColor=FLinearColor::Black;
    Target->InitCustomFormat(32,32,PF_A32B32G32R32F,true);
    Target->UpdateResourceImmediate(true);
    auto Measure=[&](float NdotV,float Expected,const TCHAR* Label,
                     TOptional<FLinearColor>* SkinOpaque = nullptr,
                     TOptional<FLinearColor>* GrazingReadback = nullptr)
    {
        MID->SetScalarParameterValue(TEXT("ProbeCosine"),NdotV);
        UKismetRenderingLibrary::ClearRenderTarget2D(World,Target.Get(),FLinearColor::Black);
        UKismetRenderingLibrary::DrawMaterialToRenderTarget(World,Target.Get(),MID.Get());
        FlushRenderingCommands();
        auto* Resource=Target->GameThread_GetRenderTargetResource();
        TArray<FLinearColor> Pixels;
        FReadSurfaceDataFlags Flags(RCM_MinMax);Flags.SetLinearToGamma(false);
        if(!Resource||!Resource->ReadLinearColorPixels(Pixels,Flags)||Pixels.Num()!=1024)
        {
            Test.AddError(TEXT("Linear GPU coupon readback failed"));return false;
        }
        const FLinearColor Sample=Pixels[16*32+16];
        if (GrazingReadback)
            *GrazingReadback = Sample;
        Test.AddInfo(FString::Printf(TEXT("REACHIN_UE69_LINEAR %s n.v=%.6f expected=%.7f actual=(%.7f %.7f %.7f)"),
            Label,NdotV,Expected,Sample.R,Sample.G,Sample.B));
        const bool bOK = SkinOpaque ? SkinTransmissionMatches(Sample, Expected, *SkinOpaque) :
            FMath::IsNearlyEqual(Sample.R,Expected,.015f) && FMath::IsNearlyEqual(Sample.G,Expected,.015f) &&
            FMath::IsNearlyEqual(Sample.B,Expected,.015f);
        if (bOK && SkinOpaque && Expected == 0.f)
            *SkinOpaque = Sample;
        return Test.TestTrue(FString::Printf(TEXT("Linear GPU coupon %s"),Label),bOK);
    };
    bool bOK=true;
    const FVector3f RGB(121.0f/255,66.0f/255,0);
    for(const auto& Angle:{TPair<float,const TCHAR*>(1,TEXT("0deg")),TPair<float,const TCHAR*>(.5f,TEXT("60deg")),
                             TPair<float,const TCHAR*>(.2588190451f,TEXT("75deg"))})
    {
        bOK &= Measure(Angle.Key,1-NativeOpacityReference(RGB,55.0f/255,Angle.Key,Beta->R),Angle.Value);
    }

    // Same native graph, real invalid RGB in the sampled texture. Expected
    // fallback is the straight linear BaseColor A (not multiplied by optics).
    TStrongObjectPtr<UTexture2D> Bad(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FNativeImage BadData=ImageData;
    BadData.BGRA[Offset]=204;BadData.BGRA[Offset+1]=153;BadData.BGRA[Offset+2]=230;
    Bad->Source.Init(Resolution,Resolution,1,1,TSF_BGRA8,BadData.BGRA.GetData());
    Bad->SRGB=false;Bad->CompressionSettings=TC_Default;Bad->CompressionNone=true;
    Bad->CompressionNoAlpha=false;Bad->bFlipGreenChannel=false;
    Bad->MipGenSettings=TMGS_NoMipmaps;Bad->AddressX=TA_Wrap;Bad->AddressY=TA_Clamp;
    Bad->Filter=TF_Bilinear;Bad->NeverStream=true;Bad->VirtualTextureStreaming=false;
    Bad->PostEditChange();
    FString ReadyError;
    UTexture2D* BadTextures[]{Bad.Get()};
    if(!FinishNativeTextures(MakeArrayView(BadTextures),ReadyError))
    {
        Test.AddError(ReadyError);return false;
    }
    MID->SetTextureParameterValue(TEXT("ProbeOptics"),Bad.Get());
    bOK &= Measure(.5f,1-55.0f/255,TEXT("invalid-partition-linear-A-fallback"));
    // #232: frozen RGB8 and f32 reference from reachin-export's skin_coupling
    // example. B-only 100D is independent of Beta. No skin shading in this probe.
    enum class EGrazingControl { Default, Opaque, WeakTransmission };
    struct FThroughProbe
    {
        const TCHAR* Name;
        uint8 R, G, B;
        float Normal = -1.f, Oblique = -1.f;
        EGrazingControl Grazing = EGrazingControl::Default;
    };
    const FThroughProbe Probes[] = {
        {TEXT("hole"), 0, 0, 0, 1.f, 1.f},
        {TEXT("opaque"), 255, 0, 0, 0.f, 0.f, EGrazingControl::Opaque},
        {TEXT("20d"), 159, 60, 0, .61176467f, .45936280f},
        {TEXT("20d-stretched"), 116, 66, 0, .80392158f, .68661743f},
        {TEXT("100d"), 0, 0, 252, .01176471f, .01176471f, EGrazingControl::WeakTransmission},
        {TEXT("100d-stretched"), 0, 0, 216, .15294117f, .15294117f, EGrazingControl::WeakTransmission},
        {TEXT("full"), 255, 128, 0},
        {TEXT("invalid"), 32, 64, 0},
        {TEXT("coupon"), 121, 66, 0}
    };
    // The original two skin controls and the five grazing controls are
    // separate readbacks; never substitute a different capture for either.
    TOptional<FLinearColor> OpaqueNormal, OpaqueOblique;
    constexpr int32 GrazingAngles[] = {0, 45, 60, 75, 85};
    TOptional<FLinearColor> GrazingOpaque[UE_ARRAY_COUNT(GrazingAngles)];
    for (const FThroughProbe& Probe : Probes)
    {
        TStrongObjectPtr<UTexture2D> Layer(NewObject<UTexture2D>(GetTransientPackage(), NAME_None, RF_Transient));
        const uint8 Pixel[] = {Probe.B, Probe.G, Probe.R, 255};
        Layer->Source.Init(1, 1, 1, 1, TSF_BGRA8, Pixel);
        Layer->SRGB = false;
        Layer->CompressionNone = true;
        Layer->MipGenSettings = TMGS_NoMipmaps;
        Layer->NeverStream = true;
        Layer->VirtualTextureStreaming = false;
        Layer->PostEditChange();
        UTexture2D* Textures[] = {Layer.Get()};
        if (!FinishNativeTextures(MakeArrayView(Textures), ReadyError))
        {
            Test.AddError(ReadyError);
            return false;
        }
        MID->SetTextureParameterValue(TEXT("ProbeOptics"), Layer.Get());
        if (Probe.Normal >= 0.f)
        {
            bOK &= Measure(1.f, Probe.Normal, *FString::Printf(TEXT("skin-%s-0"), Probe.Name), &OpaqueNormal);
            bOK &= Measure(.5f, Probe.Oblique, *FString::Printf(TEXT("skin-%s-60"), Probe.Name), &OpaqueOblique);
        }
        const FVector3f Channels(Probe.R/255.f, Probe.G/255.f, Probe.B/255.f);
        for (int32 Index = 0; Index < UE_ARRAY_COUNT(GrazingAngles); ++Index)
        {
            const int32 Degrees = GrazingAngles[Index];
            const float Mu = FMath::Cos(FMath::DegreesToRadians(float(Degrees)));
            const float Gain = 1.f - NativeOpacityReference(Channels, 55.f/255, Mu, Beta->R);
            const FString Label = FString::Printf(TEXT("grazing-%s-%d"), Probe.Name, Degrees);
            TOptional<FLinearColor> Readback;
            bOK &= Measure(Mu, Gain, *Label, nullptr, &Readback);
            if (Probe.Grazing == EGrazingControl::Opaque)
            {
                const bool bValid = Readback.IsSet() && GrazingOpaqueMatches(Readback.GetValue());
                bOK &= Test.TestTrue(Label + TEXT(" measured opaque within 0.002"), bValid);
                if (bValid)
                    GrazingOpaque[Index] = Readback;
            }
            else if (Probe.Grazing == EGrazingControl::WeakTransmission)
            {
                bOK &= Test.TestTrue(Label + TEXT(" resolves weak transmission over matched opaque"),
                    Readback.IsSet() &&
                    GrazingWeakTransmissionMatches(Readback.GetValue(), Gain, GrazingOpaque[Index]));
            }
        }
    }
    MID->SetTextureParameterValue(TEXT("ProbeOptics"), Optics);
    // A second controlled core recipe differs only in oiliness; independently
    // sample the native ORM G channel on GPU. This validates roughness
    // *inputs*, not a specular beauty/coupon lobe or calibrated gloss.
    FString Glossier=Recipe;
    if(Glossier.ReplaceInline(TEXT("\"oiliness\": 0.25"),TEXT("\"oiliness\": 0.75"),ESearchCase::CaseSensitive)!=1)
    {
        Test.AddError(TEXT("Could not form controlled glossy recipe"));return false;
    }
    FCoreMesh High; FString HighError;
    if(!GenerateCoreMesh(Glossier, {}, {}, false, High, HighError, true) ||
        !High.Material || !High.Material->ORM || !Payload.ORM)
    {
        Test.AddError(TEXT("High gloss control generation failed: ")+HighError);return false;
    }
    const FNativeImage& HighData=High.Material->ORM.GetValue();
    const uint8 LowG=Payload.ORM->BGRA[Offset+1], HighG=HighData.BGRA[Offset+1];
    bOK &= Test.TestTrue(TEXT("Higher oiliness reduces baked roughness"),HighG<LowG);
    TStrongObjectPtr<UTexture2D> HighTexture(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    HighTexture->Source.Init(HighData.Width,HighData.Height,1,1,TSF_BGRA8,HighData.BGRA.GetData());
    HighTexture->SRGB=false;HighTexture->CompressionSettings=TC_Default;HighTexture->CompressionNone=true;
    HighTexture->CompressionNoAlpha=false;HighTexture->bFlipGreenChannel=false;
    HighTexture->MipGenSettings=TMGS_NoMipmaps;HighTexture->AddressX=TA_Wrap;HighTexture->AddressY=TA_Clamp;
    HighTexture->Filter=TF_Bilinear;HighTexture->NeverStream=true;HighTexture->VirtualTextureStreaming=false;
    HighTexture->PostEditChange();
    UTexture2D* HighTextures[]{HighTexture.Get()};
    if(!FinishNativeTextures(MakeArrayView(HighTextures),ReadyError))
    {
        Test.AddError(ReadyError);return false;
    }
    MID->SetScalarParameterValue(TEXT("ProbeMode"),1);
    bOK &= Measure(1,LowG/255.0f,TEXT("low-gloss-linear-ORM-G"));
    MID->SetTextureParameterValue(TEXT("ProbeORM"),HighTexture.Get());
    bOK &= Measure(1,HighG/255.0f,TEXT("high-gloss-linear-ORM-G"));
    return bOK;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMaterialGraphTest,
    "ReachinStockings.Material.NativeGraphWithRenderer",
    EAutomationTestFlags::EditorContext | EAutomationTestFlags::EngineFilter)

bool FReachinMaterialGraphTest::RunTest(const FString&)
{
    FString Recipe, CaptureError;
    FCoreMesh Core;
    if (!Reachin::ReadRecipe(Reachin::PluginRelativePath(TEXT("Resources/black.rsk.json")), Recipe, CaptureError) ||
        !Reachin::GenerateCoreMesh(Recipe, {}, {}, false, Core, CaptureError, true))
    {
        AddError(CaptureError); return false;
    }
    if (!TestTrue(TEXT("Actual shared ABI material + geometry"),
        Core.Material.IsSet() && Core.Vertices.Num()==3164 && Core.Indices.Num()==15918))
        return false;
    FNativeMaterialPayload P=MoveTemp(Core.Material.GetValue());
    if (!TestTrue(TEXT("Frozen #60 texture data and tangents"),
        P.BaseColor && P.Normal && P.ORM && P.Optics && P.bHasTangents))
        return false;
    // Strong ownership through the transient build, which may schedule
    // shader compilation and GC. No saved project assets touched.
    TStrongObjectPtr<UMaterial> Master(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialInstanceConstant> MIC(NewObject<UMaterialInstanceConstant>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialFunction> Function(NewObject<UMaterialFunction>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Base(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Normal(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> ORM(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Optics(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FNativeMaterialStage Stage{Function.Get(),Master.Get(),MIC.Get(),Base.Get(),Normal.Get(),ORM.Get(),Optics.Get()};
    FNativeMaterialReceipt Receipt;
    FString Error;
    if(!TestTrue(TEXT("Actual graph compile with rendering-enabled UE"),
        BuildNativeMaterialStage(P,Stage,Receipt,Error)))
    {
        AddError(Error); return false;
    }
    AddInfo(TEXT("REACHIN_UE69_STAGE ")+Receipt.Shading);
    TestTrue(TEXT("MIC bound to master"),MIC->Parent==Master.Get());
    TestTrue(TEXT("Two-sided translucent not masked"),
        Master->TwoSided && Master->GetBlendMode()==BLEND_Translucent);
    int32 FunctionCalls=0;
    for (UMaterialExpression* N : Master->GetExpressionCollection().Expressions)
    {
        TestFalse(TEXT("No handwritten shader expression"),N->IsA<UMaterialExpressionCustom>());
        if(const auto* Call=Cast<UMaterialExpressionMaterialFunctionCall>(N))
        {
            if(Call->MaterialFunction==Function.Get()) ++FunctionCalls;
        }
    }
    TestEqual(TEXT("One angular opacity function call"),FunctionCalls,1);
    auto CheckTexture=[&](const FNativeImage& Data,UTexture2D* Tex)
    {
        TArray64<uint8> Bytes;
        TestTrue(TEXT("Source can be read"),Tex->Source.GetMipData(Bytes,0));
        TestTrue(TEXT("Source bytes equal BGRA, no row flip"),
            Bytes.Num()==Data.BGRA.Num() &&
            FMemory::Memcmp(Bytes.GetData(),Data.BGRA.GetData(),Data.BGRA.Num())==0);
        TestTrue(TEXT("Native source texture flags"),Tex->SRGB==Data.bSRGB &&
            Tex->AddressX==TA_Wrap && Tex->AddressY==TA_Clamp &&
            Tex->CompressionNone && !Tex->CompressionNoAlpha && !Tex->bFlipGreenChannel);
    };
    CheckTexture(P.BaseColor.GetValue(),Base.Get());
    CheckTexture(P.Normal.GetValue(),Normal.Get());
    CheckTexture(P.ORM.GetValue(),ORM.Get());
    CheckTexture(P.Optics.GetValue(),Optics.Get());
    if(!VerifyNativeOpticsCoupon(*this,Function.Get(),Optics.Get(),Base.Get(),ORM.Get(),P,Recipe)) return false;

    // Separate assets for the missing-Optics/missing-normal fallback. No
    // reference to the prior function may be retained.
    P.Optics.Reset(); P.Normal.Reset(); P.bHasTangents=false;
    TStrongObjectPtr<UMaterial> FallbackMaster(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialInstanceConstant> FallbackMIC(NewObject<UMaterialInstanceConstant>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> FallbackBase(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> FallbackORM(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FNativeMaterialStage FallbackStage{nullptr,FallbackMaster.Get(),FallbackMIC.Get(),FallbackBase.Get(),nullptr,FallbackORM.Get(),nullptr};
    if(!TestTrue(TEXT("Fallback material compiles without Optics and Normal"),
        BuildNativeMaterialStage(P,FallbackStage,Receipt,Error)))
    {
        AddError(Error); return false;
    }
    TestEqual(TEXT("Fallback uses baked alpha"),Receipt.Opacity,FString(TEXT("Baked alpha only")));
    TestEqual(TEXT("Fallback uses mesh normals"),Receipt.Normal,FString(TEXT("Mesh normal; no normal map")));
    for (UMaterialExpression* N : FallbackMaster->GetExpressionCollection().Expressions)
        TestFalse(TEXT("No stale Optics graph"),N->IsA<UMaterialExpressionMaterialFunctionCall>());

    P.BaseColor.Reset(); P.ORM.Reset();
    TStrongObjectPtr<UMaterial> ScalarMaster(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialInstanceConstant> ScalarMIC(NewObject<UMaterialInstanceConstant>(GetTransientPackage(),NAME_None,RF_Transient));
    FNativeMaterialStage ScalarStage{nullptr,ScalarMaster.Get(),ScalarMIC.Get(),nullptr,nullptr,nullptr,nullptr};
    if(!TestTrue(TEXT("Fallback material compiles without any maps"),
        BuildNativeMaterialStage(P,ScalarStage,Receipt,Error)))
    {
        AddError(Error);return false;
    }
    TestEqual(TEXT("Fallback uses scalar geometry opacity"),Receipt.Opacity,FString(TEXT("Scalar geometry opacity only")));

    AddInfo(TEXT("Native shader-map, source readback and linear angular/roughness coupon only; beauty and three-host response remain separate."));
    return true;
}
}
#endif
