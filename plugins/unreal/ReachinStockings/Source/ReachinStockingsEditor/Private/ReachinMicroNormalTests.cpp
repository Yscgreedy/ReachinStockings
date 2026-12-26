#include "ReachinMaterialAssets.h"
#include "ReachinStaticMesh.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Editor.h"
#include "Engine/StaticMesh.h"
#include "Engine/Texture2D.h"
#include "Engine/TextureRenderTarget2D.h"
#include "HAL/FileManager.h"
#include "Kismet/KismetRenderingLibrary.h"
#include "MaterialEditingLibrary.h"
#include "MaterialShared.h"
#include "Materials/Material.h"
#include "Materials/MaterialExpressionAdd.h"
#include "Materials/MaterialExpressionConstant.h"
#include "Materials/MaterialExpressionConstant2Vector.h"
#include "Materials/MaterialExpressionMaterialFunctionCall.h"
#include "Materials/MaterialExpressionFunctionInput.h"
#include "Materials/MaterialExpressionMultiply.h"
#include "Materials/MaterialExpressionNormalize.h"
#include "Materials/MaterialExpressionSubtract.h"
#include "Materials/MaterialExpressionConstant3Vector.h"
#include "Materials/MaterialExpressionSubstrate.h"
#include "Materials/MaterialExpressionTextureCoordinate.h"
#include "Materials/MaterialExpressionTextureSampleParameter2D.h"
#include "Materials/MaterialExpressionVectorParameter.h"
#include "Materials/MaterialFunction.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Materials/MaterialInstanceDynamic.h"
#include "Misc/AutomationTest.h"
#include "Misc/PackageName.h"
#include "Misc/Paths.h"
#include "RenderUtils.h"
#include "TextureCompiler.h"
#include "RenderingThread.h"
#include "StaticMeshOperations.h"
#include "UObject/MetaData.h"
#include "UObject/Package.h"
#include "UObject/SavePackage.h"
#include "UObject/StrongObjectPtr.h"

namespace Reachin
{
namespace
{
constexpr const TCHAR* MeshPackage=TEXT("/Game/ReachinMicroQA/Frozen");
constexpr const TCHAR* MeshPath=TEXT("/Game/ReachinMicroQA/Frozen.Frozen");

bool Capture(FAutomationTestBase& Test, FString& Recipe, FCoreMesh& Core, bool Micro)
{
    FString Error;
    if (!ReadRecipe(PluginRelativePath(TEXT("Resources/black.rsk.json")),Recipe,Error) ||
        !GenerateCoreMesh(Recipe,{}, {},false,Core,Error,true,Micro) || !Core.Material)
    {
        Test.AddError(Error);
        return false;
    }
    return true;
}

bool Near(FVector2f A,FVector2f B)
{
    return FMath::IsNearlyEqual(A.X,B.X,1e-4f) &&
        FMath::IsNearlyEqual(A.Y,B.Y,FMath::Max(1e-4f,FMath::Abs(B.Y)*2e-7f));
}

bool SameImage(const TOptional<FNativeImage>& A,const TOptional<FNativeImage>& B)
{
    return A.IsSet()==B.IsSet() && (!A || (A->Width==B->Width && A->Height==B->Height &&
        A->bSRGB==B->bSRGB && A->BGRA==B->BGRA));
}

FVector3f ReferenceNormal(FVector3f Baked,FVector3f MicroRGB)
{
    // Quaternion rotation is independent of the production cross-product formula.
    const FVector3f Z(0,0,1);
    FVector3f B=Baked.GetSafeNormal();
    if (B.IsNearlyZero()) B=Z;
    const FVector3f Raw=MicroRGB*2-FVector3f(1,1,1);
    const FVector3f Detail=FMath::Lerp(Z,Raw,.35f).GetSafeNormal();
    return B.Z<=-.99999f ? B :
        FQuat4f::FindBetweenNormals(Z,B).RotateVector(Detail).GetSafeNormal();
}

bool CheckGraph(FAutomationTestBase& Test, UMaterial* Master, UMaterialFunction* Function, UTexture2D* Micro,
    const FNativeMaterialPayload& P)
{
    if (!Master || !Function || !Micro || !P.MicroNormal) { Test.AddError(TEXT("Missing layered assets"));return false; }
    UMaterialExpressionMaterialFunctionCall* Layer=nullptr;
    UMaterialExpressionTextureSampleParameter2D* Sample=nullptr;
    for (UMaterialExpression* N:Master->GetExpressionCollection().Expressions)
    {
        if (auto* C=Cast<UMaterialExpressionMaterialFunctionCall>(N); C && C->MaterialFunction==Function) Layer=C;
        if (auto* T=Cast<UMaterialExpressionTextureSampleParameter2D>(N);
            T && T->ParameterName==TEXT("Reachin_MicroNormal")) Sample=T;
    }
    bool NormalLinked=false, HasActualUV=false, PinConnected=false, MacroBound=false, OpacityUntouched=false;
    if (Layer && Sample)
    {
        const auto* Root=Master->GetEditorOnlyData();
        UMaterialExpression* Opacity=nullptr;
        if (Substrate::IsSubstrateEnabled())
        {
            auto* Weight=Cast<UMaterialExpressionSubstrateWeight>(Root->FrontMaterial.Expression);
            auto* Slab=Weight?Cast<UMaterialExpressionSubstrateSlabBSDF>(Weight->A.Expression):nullptr;
            NormalLinked=Slab && Slab->Normal.Expression==Layer;
            Opacity=Weight?Weight->Weight.Expression:nullptr;
        }
        else
        {
            NormalLinked=Root->Normal.Expression==Layer;
            Opacity=Root->Opacity.Expression;
        }
        auto* OpticsCall=Cast<UMaterialExpressionMaterialFunctionCall>(Opacity);
        OpacityUntouched=P.Optics ?
            (OpticsCall && OpticsCall!=Layer && OpticsCall->MaterialFunction!=Function) :
            (Opacity && Opacity!=Layer);
        for (const auto& Pin:Layer->FunctionInputs)
        {
            if (!Pin.ExpressionInput) continue;
            if (Pin.ExpressionInput->InputName==TEXT("MicroRGB")) PinConnected=Pin.Input.Expression==Sample;
            else if (Pin.ExpressionInput->InputName==TEXT("Baked"))
            {
                if (P.Normal)
                {
                    auto* Normal=Cast<UMaterialExpressionNormalize>(Pin.Input.Expression);
                    auto* Sub=Normal?Cast<UMaterialExpressionSubtract>(Normal->VectorInput.Expression):nullptr;
                    auto* Mul=Sub?Cast<UMaterialExpressionMultiply>(Sub->A.Expression):nullptr;
                    auto* One=Sub?Cast<UMaterialExpressionConstant>(Sub->B.Expression):nullptr;
                    auto* Two=Mul?Cast<UMaterialExpressionConstant>(Mul->B.Expression):nullptr;
                    auto* Tex=Mul?Cast<UMaterialExpressionTextureSampleParameter2D>(Mul->A.Expression):nullptr;
                    auto* Native=Tex?Cast<UTexture2D>(Tex->Texture):nullptr;
                    TArray64<uint8> RawMacro;
                    MacroBound=Tex && Tex->ParameterName==TEXT("Reachin_Normal") && Native &&
                        !Tex->Coordinates.Expression && Tex->ConstCoordinate==0 && One && One->R==1 && Two && Two->R==2 &&
                        !Native->SRGB && !Native->bFlipGreenChannel && Native->Source.GetMipData(RawMacro,0) &&
                        RawMacro.Num()==P.Normal->BGRA.Num() &&
                        FMemory::Memcmp(RawMacro.GetData(),P.Normal->BGRA.GetData(),RawMacro.Num())==0;
                }
                else
                {
                    auto* Z=Cast<UMaterialExpressionConstant3Vector>(Pin.Input.Expression);
                    MacroBound=Z && Z->Constant==FLinearColor(0,0,1,1);
                }
            }
        }
        // Inspect the actual coordinate subtree, including both reflections;
        // the ordinary macro map must still sample UV0 without tiling.
        const auto Eq=[](UMaterialExpression* N,float X,float Y)
        {
            auto* V=Cast<UMaterialExpressionConstant2Vector>(N);
            return V && Near(FVector2f(V->R,V->G),FVector2f(X,Y));
        };
        auto* Add=Cast<UMaterialExpressionAdd>(Sample->Coordinates.Expression);
        auto* Mul=Add?Cast<UMaterialExpressionMultiply>(Add->A.Expression):nullptr;
        auto* Core=Mul?Cast<UMaterialExpressionAdd>(Mul->A.Expression):nullptr;
        auto* Reflect=Core?Cast<UMaterialExpressionMultiply>(Core->A.Expression):nullptr;
        auto* UV=Reflect?Cast<UMaterialExpressionTextureCoordinate>(Reflect->A.Expression):nullptr;
        HasActualUV=UV && UV->CoordinateIndex==0 && !UV->UnMirrorU && !UV->UnMirrorV &&
            Eq(Reflect->B.Expression,1,-1) && Eq(Core->B.Expression,0,1) &&
            Eq(Mul->B.Expression,P.MicroTileScale.X,-P.MicroTileScale.Y) && Eq(Add->B.Expression,0,1);
    }
    TArray64<uint8> Bytes;
    return Test.TestTrue(TEXT("Actual tiled UV0, texture, and normal pin"),Layer && Sample && Sample->Texture==Micro &&
        PinConnected && HasActualUV && NormalLinked && MacroBound && OpacityUntouched && Master->bTangentSpaceNormal) &&
        Test.TestTrue(TEXT("Linear micro data and periodic mip policy"),
            !Micro->SRGB && Micro->AddressX==TA_Wrap && Micro->AddressY==TA_Wrap &&
            Micro->MipGenSettings==TMGS_SimpleAverage && Micro->Filter==TF_Trilinear &&
            Micro->CompressionNone && !Micro->bFlipGreenChannel && Micro->GetNumMips()>1) &&
        Test.TestTrue(TEXT("Lossless source, no second green/row conversion"),
            Micro->Source.GetMipData(Bytes,0) && Bytes.Num()==P.MicroNormal->BGRA.Num() &&
            FMemory::Memcmp(Bytes.GetData(),P.MicroNormal->BGRA.GetData(),Bytes.Num())==0);
}


bool VerifyLayerFunction(FAutomationTestBase& Test, UMaterialFunction* Function)
{
    UWorld* World=GEditor ? GEditor->GetEditorWorldContext().World() : nullptr;
    if (!World || !Function) return false;
    TStrongObjectPtr<UMaterial> Coupon(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    Coupon->SetShadingModel(MSM_Unlit); Coupon->BlendMode=BLEND_Opaque;
    auto New=[&](TSubclassOf<UMaterialExpression> Class)
    {
        return UMaterialEditingLibrary::CreateMaterialExpressionEx(Coupon.Get(),nullptr,Class,nullptr,0,0,false);
    };
    auto* B=Cast<UMaterialExpressionVectorParameter>(New(UMaterialExpressionVectorParameter::StaticClass()));
    auto* D=Cast<UMaterialExpressionVectorParameter>(New(UMaterialExpressionVectorParameter::StaticClass()));
    auto* F=Cast<UMaterialExpressionMaterialFunctionCall>(New(UMaterialExpressionMaterialFunctionCall::StaticClass()));
    auto* H=Cast<UMaterialExpressionConstant>(New(UMaterialExpressionConstant::StaticClass()));
    auto* M=Cast<UMaterialExpressionMultiply>(New(UMaterialExpressionMultiply::StaticClass()));
    auto* A=Cast<UMaterialExpressionAdd>(New(UMaterialExpressionAdd::StaticClass()));
    if (!B || !D || !F || !H || !M || !A || !F->SetMaterialFunction(Function)) return false;
    B->ParameterName=TEXT("BakedProbe"); B->DefaultValue=FLinearColor(0,0,1);
    D->ParameterName=TEXT("DetailProbe"); D->DefaultValue=FLinearColor(.5f,.5f,1);
    int32 Connected=0;
    for (auto& Pin:F->FunctionInputs)
    {
        if (!Pin.ExpressionInput) continue;
        if (Pin.ExpressionInput->InputName==TEXT("Baked")) Pin.Input.Connect(0,B);
        else if (Pin.ExpressionInput->InputName==TEXT("MicroRGB")) Pin.Input.Connect(0,D);
        else continue;
        ++Connected;
    }
    if (Connected!=2) return false;
    H->R=.5f; M->A.Connect(0,F); M->B.Connect(0,H);
    A->A.Connect(0,M); A->B.Connect(0,H);
    Coupon->GetEditorOnlyData()->EmissiveColor.Connect(0,A);
    const auto Errors=UMaterialEditingLibrary::RecompileMaterial(Coupon.Get());
    const FMaterialResource* Res=Coupon->GetMaterialResource(GMaxRHIShaderPlatform);
    if (!Errors.IsEmpty() || !Res || !Res->GetGameThreadShaderMap() || !Res->IsGameThreadShaderMapComplete())
    { Test.AddError(TEXT("Layered native coupon did not compile")); return false; }
    TStrongObjectPtr<UMaterialInstanceDynamic> MID(UMaterialInstanceDynamic::Create(Coupon.Get(),GetTransientPackage()));
    TStrongObjectPtr<UTextureRenderTarget2D> Target(NewObject<UTextureRenderTarget2D>(GetTransientPackage(),NAME_None,RF_Transient));
    Target->InitCustomFormat(16,16,PF_A32B32G32R32F,true); Target->UpdateResourceImmediate(true);
    struct FCase { const TCHAR* Name;FVector3f Baked;FVector3f Detail; };
    const FCase Cases[]{
        {TEXT("flat"),{.34f,.22f,.91f},{.5f,.5f,1}},
        {TEXT("flat8"),{.34f,.22f,.91f},{128.f/255,128.f/255,1}},
        {TEXT("tilted"),{.34f,.22f,.91f},{.70f,.38f,.93f}},
        {TEXT("mirror"),{.34f,-.22f,.91f},{.70f,.62f,.93f}},
        {TEXT("micro-only"),{0,0,1},{.70f,.38f,.93f}},
        {TEXT("opposite-guard"),{0,0,-1},{.70f,.38f,.93f}},
        {TEXT("zero-base"),{0,0,0},{.70f,.38f,.93f}}};
    bool bOK=true;
    for (const FCase& C:Cases)
    {
        MID->SetVectorParameterValue(TEXT("BakedProbe"),FLinearColor(C.Baked.X,C.Baked.Y,C.Baked.Z,1));
        MID->SetVectorParameterValue(TEXT("DetailProbe"),FLinearColor(C.Detail.X,C.Detail.Y,C.Detail.Z,1));
        UKismetRenderingLibrary::ClearRenderTarget2D(World,Target.Get(),FLinearColor::Black);
        UKismetRenderingLibrary::DrawMaterialToRenderTarget(World,Target.Get(),MID.Get());
        FlushRenderingCommands();
        TArray<FLinearColor> Pixels;
        FReadSurfaceDataFlags Flags(RCM_MinMax);Flags.SetLinearToGamma(false);
        if (!Target->GameThread_GetRenderTargetResource()->ReadLinearColorPixels(Pixels,Flags) || Pixels.Num()!=256) return false;
        const FLinearColor S=Pixels[136];
        const FVector3f Actual=FVector3f(S.R,S.G,S.B)*2-FVector3f(1,1,1);
        const float E=FVector3f::Distance(Actual,ReferenceNormal(C.Baked,C.Detail));
        Test.AddInfo(FString::Printf(TEXT("REACHIN_UE98_LAYER %s vector error %.8g"),C.Name,E));
        bOK &= Test.TestTrue(C.Name,FMath::IsFinite(E)&&E<.005f);
    }
    return bOK;
}


FVector3f Pattern(int32 X,int32 Y)
{
    // Every axis, row and color channel differs. Sampling wrong V phase,
    // clamping, unmirroring or a second green flip produces a large error.
    return FVector3f(float((10+7*X+3*Y)%241),float((29+11*X+19*Y)%239),
                     float((39+5*X+17*Y)%251))/255.0f;
}
FVector3f ExpectedMicroSample(double U,double V)
{
    constexpr int32 N=64;
    const double X=U*N-.5,Y=V*N-.5;
    const int32 I=FMath::FloorToInt(X),J=FMath::FloorToInt(Y);
    const float FX=float(X-I),FY=float(Y-J);
    const auto P=[](int32 A,int32 B)
    {
        return Pattern((A%N+N)%N,(B%N+N)%N);
    };
    return FMath::Lerp(FMath::Lerp(P(I,J),P(I+1,J),FX),
        FMath::Lerp(P(I,J+1),P(I+1,J+1),FX),FY);
}

bool VerifyMicroSampling(FAutomationTestBase& Test,FVector2f Tile)
{
    UWorld* World=GEditor ? GEditor->GetEditorWorldContext().World() : nullptr;
    if (!World) return false;
    FNativeImage Data;Data.Width=Data.Height=64;Data.bSRGB=false;
    Data.BGRA.SetNumUninitialized(64*64*4);
    for (int32 Y=0;Y<64;++Y) for (int32 X=0;X<64;++X)
    {
        const FVector3f C=Pattern(X,Y);
        const int32 I=4*(64*Y+X);
        Data.BGRA[I]=uint8(FMath::RoundToInt(C.Z*255));
        Data.BGRA[I+1]=uint8(FMath::RoundToInt(C.Y*255));
        Data.BGRA[I+2]=uint8(FMath::RoundToInt(C.X*255));
        Data.BGRA[I+3]=255;
    }
    TStrongObjectPtr<UMaterial> Coupon(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Texture(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FString Error;
    if (!BuildMicroSamplingProbeForTest(Coupon.Get(),Texture.Get(),Data,Tile,Error))
    { Test.AddError(Error);return false; }
    TStrongObjectPtr<UMaterialInstanceDynamic> MID(UMaterialInstanceDynamic::Create(Coupon.Get(),GetTransientPackage()));
    TStrongObjectPtr<UTextureRenderTarget2D> Target(NewObject<UTextureRenderTarget2D>(GetTransientPackage(),NAME_None,RF_Transient));
    Target->InitCustomFormat(16,16,PF_A32B32G32R32F,true);
    Target->UpdateResourceImmediate(true);
    const FVector2f UVs[]{
        {.137f,.183f},{-.137f,.183f},{.137f,-.183f},{.137f,.817f},
        {0,.183f},{1,.183f},{.137f,1},{.137f,1-1/Tile.Y}
    };
    const TCHAR* Names[]{TEXT("fractional-V"),TEXT("negative-U"),TEXT("negative-V"),TEXT("mirror-V"),
        TEXT("U-seam-0"),TEXT("U-seam-1"),TEXT("V-seam-0"),TEXT("V-seam-1")};
    TArray<FVector3f> Actuals;
    bool bOK=true;
    for (int32 K=0;K<UE_ARRAY_COUNT(UVs);++K)
    {
        const FVector2f UV=UVs[K];
        // Explicit UV parameter replaces only the UV0 source in this coupon;
        // production MicroCoordinates and the actual native sampler are reused.
        // Constant UV means mip 0; moving minification is a separate gate.
        MID->SetVectorParameterValue(TEXT("ProbeUV"),FLinearColor(UV.X,UV.Y,0,1));
        UKismetRenderingLibrary::ClearRenderTarget2D(World,Target.Get(),FLinearColor::Black);
        UKismetRenderingLibrary::DrawMaterialToRenderTarget(World,Target.Get(),MID.Get());
        FlushRenderingCommands();
        TArray<FLinearColor> Pixels;
        FReadSurfaceDataFlags Flags(RCM_MinMax);Flags.SetLinearToGamma(false);
        if (!Target->GameThread_GetRenderTargetResource()->ReadLinearColorPixels(Pixels,Flags) ||
            Pixels.Num()!=256) return false;
        const FVector3f Actual(Pixels[136].R,Pixels[136].G,Pixels[136].B);
        Actuals.Add(Actual);
        const FVector3f Want=ExpectedMicroSample(double(UV.X)*Tile.X,1-(1-double(UV.Y))*Tile.Y);
        const float ErrorNorm=FVector3f::Distance(Actual,Want);
        Test.AddInfo(FString::Printf(TEXT("REACHIN_UE98_SAMPLE %s error %.8g"),Names[K],ErrorNorm));
        bOK &= Test.TestTrue(Names[K],FMath::IsFinite(ErrorNorm)&&ErrorNorm<.015f);
    }
    // The selected asymmetric fixture separates the incorrect phase and
    // normal-vs-mirrored sample by much more than the acceptance tolerance.
    const FVector3f Wrong=ExpectedMicroSample(double(UVs[0].X)*Tile.X,double(UVs[0].Y)*Tile.Y);
    bOK &= Test.TestTrue(TEXT("Fractional phase negative is distinguishable"),FVector3f::Distance(Actuals[0],Wrong)>.1f);
    bOK &= Test.TestTrue(TEXT("Mirrored sample differs"),FVector3f::Distance(Actuals[0],Actuals[1])>.1f);
    bOK &= Test.TestTrue(TEXT("Periodic U seam"),FVector3f::Distance(Actuals[4],Actuals[5])<.015f);
    bOK &= Test.TestTrue(TEXT("Periodic V seam"),FVector3f::Distance(Actuals[6],Actuals[7])<.015f);
    return bOK;
}

bool SaveAsset(UObject* Asset)
{
    const FString Path=FPackageName::LongPackageNameToFilename(Asset->GetOutermost()->GetName(),FPackageName::GetAssetPackageExtension());
    FSavePackageArgs Args; Args.TopLevelFlags=RF_Public|RF_Standalone;
    return IFileManager::Get().MakeDirectory(*FPaths::GetPath(Path),true) &&
        UPackage::SavePackage(Asset->GetOutermost(),Asset,*Path,Args);
}
bool PersistentBundle(FAutomationTestBase& Test,UStaticMesh* Mesh,const FNativeMaterialPayload& P,bool bSave)
{
    auto* MIC=Mesh?Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0)):nullptr;
    UMaterial* Master=MIC?Cast<UMaterial>(MIC->Parent):nullptr;
    if (!Master) return false;
    const FString Root=FPackageName::GetLongPackagePath(MIC->GetOutermost()->GetName());
    const auto Get=[&](const TCHAR* Name)->UObject*
    {
        const FString Path=(Root/Name)+TEXT(".")+Name;
        if (UObject* Existing=FindObject<UObject>(nullptr,*Path)) return Existing;
        return StaticLoadObject(UObject::StaticClass(),nullptr,*Path);
    };
    UMaterialFunction* Function=Cast<UMaterialFunction>(Get(TEXT("MF_LayeredNormals")));
    UTexture2D* Micro=Cast<UTexture2D>(Get(TEXT("TF_MicroNormal")));
    if (!Micro) return false;
    TArray<UTexture*> Pending{Micro};
    FTextureCompilingManager::Get().FinishCompilation(Pending);
    FlushRenderingCommands();
    if (!CheckGraph(Test,Master,Function,Micro,P)) return false;
    for (const TCHAR* Role:{TEXT("TF_BaseColor"),TEXT("TF_Normal"),TEXT("TF_ORM"),TEXT("TF_OpticsV1"),
        TEXT("MF_OpticsV1"),TEXT("M_Stocking"),TEXT("MI_Stocking"),TEXT("TF_MicroNormal"),TEXT("MF_LayeredNormals")})
    {
        UObject* A=Get(Role);
        if (!Test.TestTrue(TEXT("Independent persistent ownership"),
            A && A->HasAllFlags(RF_Public|RF_Standalone) &&
            FString(A->GetOutermost()->GetMetaData().GetValue(A,TEXT("ReachinStockings.MaterialOwner.V1")))==MeshPackage))
            return false;
        if (bSave && !SaveAsset(A)) return false;
    }
    return !bSave || SaveAsset(Mesh);
}
}


IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMicroPayloadTest,"ReachinStockings.MicroNormals.Payload",
    EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinMicroPayloadTest::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Old,Core;
    if (!Capture(*this,Recipe,Old,false) || !Capture(*this,Recipe,Core,true)) return false;
    const auto& A=*Old.Material;const auto& B=*Core.Material;
    TestFalse(TEXT("Legacy default has no extra micro image"),A.MicroNormal.IsSet());
    if (!TestTrue(TEXT("Opt-in actual ABI kind4 is present"),B.MicroNormal.IsSet())) return false;
    TestTrue(TEXT("Other material inputs intact"),SameImage(A.BaseColor,B.BaseColor)&&SameImage(A.Normal,B.Normal)&&
        SameImage(A.ORM,B.ORM)&&SameImage(A.Optics,B.Optics)&&FMemory::Memcmp(&A.Surface,&B.Surface,sizeof(A.Surface))==0);
    TestTrue(TEXT("Geometry and indices identical"),Old.Vertices.Num()==Core.Vertices.Num()&&Old.Indices==Core.Indices&&
        FMemory::Memcmp(Old.Vertices.GetData(),Core.Vertices.GetData(),Core.Vertices.Num()*sizeof(ReachinVertex))==0);
    TestTrue(TEXT("Frozen reference tile"),Near(B.MicroTileScale,FVector2f(96,272.72725423f)));
    ReachinAssetsInfo Info{};Info.micro_detail_resolution=64;Info.texture_resolution=512;
    Info.result_flags=REACHIN_RESULT_HAS_REFERENCE;
    FVector2f Tile;
    TestTrue(TEXT("Closed toe"),ResolveMicroTileScale(Recipe,Info,Tile)&&Near(Tile,{96,272.72725423f}));
    FString Toe=Recipe;Toe.ReplaceInline(TEXT("\"open_toe\": false"),TEXT("\"open_toe\": true"));
    TestTrue(TEXT("Open toe"),ResolveMicroTileScale(Toe,Info,Tile)&&Near(Tile,{96,302.52099609f}));
    FString Unsupported=Recipe;
    Unsupported.ReplaceInline(TEXT("plain_sheer_nylon"),TEXT("fishnet"));
    TestTrue(TEXT("Unsupported weave -> nominal"),!ResolveMicroTileScale(Unsupported,Info,Tile)&&Tile==FVector2f(6,6));
    Info.result_flags=0;
    TestTrue(TEXT("No reference -> nominal"),!ResolveMicroTileScale(Toe,Info,Tile)&&Tile==FVector2f(6,6));

    TArray<uint8> RGBA;RGBA.Init(128,64*64*4);
    RGBA[0]=12;RGBA[1]=47;RGBA[2]=251;RGBA[3]=255;
    auto Read=[&](uint32 Kind,ReachinImageView& V,FString&)->int32
    {
        if (Kind!=REACHIN_TEXTURE_MICRO_DETAIL_NORMAL) return REACHIN_STATUS_NOT_AVAILABLE;
        V.width=V.height=64;V.channels=4;V.color_space=REACHIN_COLORSPACE_LINEAR;
        V.data=RGBA.GetData();V.byte_len=RGBA.Num();return REACHIN_STATUS_OK;
    };
    FNativeMaterialPayload Probe;FString Error;
    TestTrue(TEXT("GL kind4 green once"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true)&&
        Probe.MicroNormal&&Probe.MicroNormal->BGRA[1]==208&&Probe.MicroNormal->BGRA[2]==12);
    Info.result_flags=REACHIN_RESULT_NORMAL_DX;
    TestTrue(TEXT("DX kind4 green unchanged"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true)&&
        Probe.MicroNormal&&Probe.MicroNormal->BGRA[1]==47);
    TestTrue(TEXT("No tangent: skip kind4"),CaptureNativeMaterial(Info,B.Surface,false,Read,Probe,Error,Recipe,true)&&
        !Probe.MicroNormal&&Probe.Warnings.Num()>0);
    auto Unknown=[](uint32 Kind,ReachinImageView&,FString&)->int32 { return Kind==REACHIN_TEXTURE_MICRO_DETAIL_NORMAL ?
        REACHIN_STATUS_OUT_OF_RANGE:REACHIN_STATUS_NOT_AVAILABLE; };
    TestTrue(TEXT("Unknown old kind -> fallback"),CaptureNativeMaterial(Info,B.Surface,true,Unknown,Probe,Error,Recipe,true)&&!Probe.MicroNormal);
    auto Invalid=[&](uint32 Kind,ReachinImageView& V,FString& Error)->int32
    { int32 Status=Read(Kind,V,Error);if(Status==REACHIN_STATUS_OK)--V.byte_len;return Status; };
    TestTrue(TEXT("Malformed descriptor not bound"),CaptureNativeMaterial(Info,B.Surface,true,Invalid,Probe,Error,Recipe,true)&&!Probe.MicroNormal);
    Info.micro_detail_resolution=257;
    Info.texture_resolution=64;
    bool bMicroRead=false;
    auto Track=[&](uint32 Kind,ReachinImageView& V,FString& E)->int32
    {
        if(Kind==REACHIN_TEXTURE_MICRO_DETAIL_NORMAL)bMicroRead=true;
        return Read(Kind==REACHIN_TEXTURE_NORMAL?REACHIN_TEXTURE_MICRO_DETAIL_NORMAL:Kind,V,E);
    };
    TestTrue(TEXT("NPOT micro -> retained macro normal without requesting micro pixels"),
        CaptureNativeMaterial(Info,B.Surface,true,Track,Probe,Error,Recipe,true)&&
        !Probe.MicroNormal&&!bMicroRead&&Probe.Normal&&Probe.Normal->BGRA[1]==47&&
        Probe.Warnings.ContainsByPredicate([](const FString& W){return W.Contains(TEXT("non-power-of-two"));}));
    Info.micro_detail_resolution=64;
    Info.texture_resolution=512;
    auto Hard=[](uint32 Kind,ReachinImageView&,FString&)->int32 { return Kind==REACHIN_TEXTURE_MICRO_DETAIL_NORMAL ?
        REACHIN_STATUS_INTERNAL_PANIC:REACHIN_STATUS_NOT_AVAILABLE; };
    TestFalse(TEXT("ABI fault not missing-map fallback"),CaptureNativeMaterial(Info,B.Surface,true,Hard,Probe,Error,Recipe,true));
    AddInfo(TEXT("REACHIN_UE98_PAYLOAD_PASS"));
    return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMicroCouponTest,"ReachinStockings.MicroNormals.NativeCoupon",
    EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinMicroCouponTest::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Core;
    if (!Capture(*this,Recipe,Core,true)) return false;
    const auto& P=*Core.Material;
    TStrongObjectPtr<UMaterial> Master(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialInstanceConstant> MIC(NewObject<UMaterialInstanceConstant>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialFunction> OpticsFun(NewObject<UMaterialFunction>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UMaterialFunction> Layer(NewObject<UMaterialFunction>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Base(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Normal(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> ORM(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Optics(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Micro(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FNativeMaterialStage Stage{OpticsFun.Get(),Master.Get(),MIC.Get(),Base.Get(),Normal.Get(),ORM.Get(),Optics.Get()};
    Stage.MicroNormal=Micro.Get();Stage.LayeredNormalsFunction=Layer.Get();
    FNativeMaterialReceipt Receipt;FString Error;
    if (!BuildNativeMaterialStage(P,Stage,Receipt,Error)) { AddError(Error);return false; }
    if (!CheckGraph(*this,Master.Get(),Layer.Get(),Micro.Get(),P) || !VerifyLayerFunction(*this,Layer.Get()) || !VerifyMicroSampling(*this,P.MicroTileScale)) return false;
    AddInfo(TEXT("REACHIN_UE98_NATIVE_COUPON_PASS ")+Receipt.Shading+TEXT(" ")+Receipt.Normal);
    return true;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMicroGenerateTest,"ReachinStockings.MicroNormals.Generate",
    EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinMicroGenerateTest::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Core;
    if (!Capture(*this,Recipe,Core,true)) return false;
    const auto& P=*Core.Material;
    FGenerateInput In;In.Recipe=Recipe;In.DestinationPackage=MeshPackage;In.bGenerateNativeMaterial=true;
    UStaticMesh* Mesh=nullptr;FNativeMaterialReceipt R;FString E;
    if (!GenerateAsset(In,Mesh,E,&R) || !Mesh || !Mesh->GetMaterial(0)) { AddError(E);return false; }
    UMaterialInterface* Old=Mesh->GetMaterial(0);
    const auto Hash=FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0));
    In.bEnableMicroNormal=true;
    if (!GenerateAsset(In,Mesh,E,&R) || !Mesh || !Mesh->GetMaterial(0)) { AddError(E);return false; }
    UMaterialInterface* Layer=Mesh->GetMaterial(0);
    if (!TestTrue(TEXT("Independent bundle, unchanged mesh"),Layer!=Old &&
        FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0))==Hash)) return false;
    In.bEnableMicroNormal=false;
    if (!GenerateAsset(In,Mesh,E,&R) || !TestTrue(TEXT("Legacy bundle reuse"),R.bReused&&Mesh->GetMaterial(0)==Old))
    { AddError(E);return false; }
    In.bEnableMicroNormal=true;
    if (!GenerateAsset(In,Mesh,E,&R) || !TestTrue(TEXT("Layered bundle reuse"),R.bReused&&Mesh->GetMaterial(0)==Layer) ||
        !PersistentBundle(*this,Mesh,P,true)) { AddError(E);return false; }
    AddInfo(TEXT("REACHIN_UE98_GENERATE_PASS"));
    return true;
}
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinMicroReopenTest,"ReachinStockings.MicroNormals.Reopen",
    EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinMicroReopenTest::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Core;
    if (!Capture(*this,Recipe,Core,true)) return false;
    auto* Mesh=LoadObject<UStaticMesh>(nullptr,MeshPath);
    if (!PersistentBundle(*this,Mesh,*Core.Material,false)) return false;
    AddInfo(TEXT("REACHIN_UE98_REOPEN_PASS"));
    return true;
}
}
#endif
