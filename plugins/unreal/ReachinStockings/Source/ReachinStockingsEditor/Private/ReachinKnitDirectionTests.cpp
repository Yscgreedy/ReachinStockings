#include "ReachinMaterialAssets.h"
#include "ReachinStaticMesh.h"

#if WITH_DEV_AUTOMATION_TESTS
#include "Components/SceneCaptureComponent2D.h"
#include "Components/StaticMeshComponent.h"
#include "Editor.h"
#include "Engine/SceneCapture2D.h"
#include "Engine/StaticMesh.h"
#include "Engine/StaticMeshActor.h"
#include "Engine/TextureRenderTarget2D.h"
#include "Materials/Material.h"
#include "Kismet/KismetRenderingLibrary.h"
#include "Materials/MaterialExpressionMaterialFunctionCall.h"
#include "Materials/MaterialExpressionMultiply.h"
#include "Materials/MaterialExpressionNormalize.h"
#include "Materials/MaterialExpressionSubstrate.h"
#include "Materials/MaterialExpressionTextureSampleParameter2D.h"
#include "Materials/MaterialExpressionTransform.h"
#include "Materials/MaterialExpressionTwoSidedSign.h"
#include "Materials/MaterialInstanceConstant.h"
#include "Materials/MaterialInstanceDynamic.h"
#include "Misc/AutomationTest.h"
#include "Misc/CommandLine.h"
#include "Misc/PackageName.h"
#include "Misc/Parse.h"
#include "Misc/Paths.h"
#include "HAL/FileManager.h"
#include "StaticMeshAttributes.h"
#include "StaticMeshOperations.h"
#include "RenderingThread.h"
#include "TextureCompiler.h"
#include "UObject/MetaData.h"
#include "UObject/Package.h"
#include "UObject/SavePackage.h"
#include "UObject/StrongObjectPtr.h"

namespace Reachin
{
namespace
{
constexpr const TCHAR* Package=TEXT("/Game/ReachinKnitQA/Frozen"), *MeshPath=TEXT("/Game/ReachinKnitQA/Frozen.Frozen");

bool Capture(FAutomationTestBase& Test,FString& Recipe,FCoreMesh& Core,bool Micro,bool Knit)
{
    FString Error;
    if (!ReadRecipe(PluginRelativePath(TEXT("Resources/black.rsk.json")),Recipe,Error) ||
        !GenerateCoreMesh(Recipe,{},{},false,Core,Error,true,Micro,Knit) || !Core.Material)
    { Test.AddError(Error);return false; }
    return true;
}

bool SameImage(const TOptional<FNativeImage>& A,const TOptional<FNativeImage>& B)
{
    return A.IsSet()==B.IsSet() && (!A || (A->Width==B->Width && A->Height==B->Height &&
        A->bSRGB==B->bSRGB && A->BGRA==B->BGRA));
}

bool HasInput(UMaterialExpression* Root,UMaterialExpression* Want,TSet<UMaterialExpression*>& Seen)
{
    if (!Root || !Want || Seen.Contains(Root)) return false;
    if (Root==Want) return true;
    Seen.Add(Root);
    for (int32 I=0;const FExpressionInput* Input=Root->GetInput(I);++I)
        if (HasInput(Input->Expression,Want,Seen)) return true;
    return false;
}
bool HasInput(UMaterialExpression* Root,UMaterialExpression* Want)
{
    TSet<UMaterialExpression*> Seen;
    return HasInput(Root,Want,Seen);
}

bool SaveAsset(UObject* Asset)
{
    const FString Path=FPackageName::LongPackageNameToFilename(Asset->GetOutermost()->GetName(),FPackageName::GetAssetPackageExtension());
    FSavePackageArgs Args;Args.TopLevelFlags=RF_Public|RF_Standalone;
    return IFileManager::Get().MakeDirectory(*FPaths::GetPath(Path),true) &&
        UPackage::SavePackage(Asset->GetOutermost(),Asset,*Path,Args);
}

bool CheckBundle(FAutomationTestBase& Test,UStaticMesh* Mesh,const FNativeMaterialPayload& P,bool Save)
{
    auto* MI=Mesh?Cast<UMaterialInstanceConstant>(Mesh->GetMaterial(0)):nullptr;
    auto* Master=MI?Cast<UMaterial>(MI->Parent):nullptr;
    if (!Master) return false;
    const FString Root=FPackageName::GetLongPackagePath(MI->GetOutermost()->GetName());
    auto Asset=[&](const TCHAR* Role)->UObject*
    {
        const FString Path=(Root/Role)+TEXT(".")+Role;
        if (auto* Existing=FindObject<UObject>(nullptr,*Path)) return Existing;
        return StaticLoadObject(UObject::StaticClass(),nullptr,*Path);
    };
    auto* Micro=Cast<UTexture2D>(Asset(TEXT("TF_MicroNormal")));
    auto* Layer=Cast<UMaterialFunction>(Asset(TEXT("MF_LayeredNormals")));
    auto* Optics=Cast<UMaterialFunction>(Asset(TEXT("MF_OpticsV1")));
    if (!Micro || !Layer || !Optics) return false;
    UMaterialExpressionTextureSampleParameter2D *Sample=nullptr,*MicroSample=nullptr;
    UMaterialExpressionMaterialFunctionCall *LayerCall=nullptr,*OpticsCall=nullptr;
    for (UMaterialExpression* N:Master->GetExpressionCollection().Expressions)
    {
        if (auto* S=Cast<UMaterialExpressionTextureSampleParameter2D>(N))
        {
            if (S->ParameterName==TEXT("Reachin_KnitAxis")) Sample=S;
            if (S->ParameterName==TEXT("Reachin_MicroNormal")) MicroSample=S;
        }
        if (auto* C=Cast<UMaterialExpressionMaterialFunctionCall>(N))
        {
            if (C->MaterialFunction==Layer) LayerCall=C;
            if (C->MaterialFunction==Optics) OpticsCall=C;
        }
    }
    const auto* Editor=Master->GetEditorOnlyData();
    if (!MicroSample || !LayerCall || !OpticsCall || !Editor) return false;
    if (P.KnitAxis)
    {
        auto* Knit=Cast<UTexture2D>(Asset(TEXT("TF_KnitAxis")));
        auto* Weight=Cast<UMaterialExpressionSubstrateWeight>(Editor->FrontMaterial.Expression);
        auto* Slab=Weight?Cast<UMaterialExpressionSubstrateSlabBSDF>(Weight->A.Expression):nullptr;
        auto* Normal=Slab?Cast<UMaterialExpressionMultiply>(Slab->Normal.Expression):nullptr;
        auto* Tangent=Slab?Cast<UMaterialExpressionMultiply>(Slab->Tangent.Expression):nullptr;
        auto* NormalUnit=Normal?Cast<UMaterialExpressionNormalize>(Normal->A.Expression):nullptr;
        auto* NormalWorld=NormalUnit?Cast<UMaterialExpressionTransform>(NormalUnit->VectorInput.Expression):nullptr;
        TArray64<uint8> Raw;
        const bool Graph=Knit && Sample && Slab && MicroSample->Coordinates.Expression &&
            Sample->Coordinates.Expression==MicroSample->Coordinates.Expression && Sample->Texture==Knit &&
            Sample->SamplerType==SAMPLERTYPE_LinearColor && Sample->SamplerSource==SSM_FromTextureAsset &&
            !Master->bTangentSpaceNormal && Normal && Tangent && NormalWorld &&
            NormalWorld->TransformSourceType==TRANSFORMSOURCE_Tangent && NormalWorld->TransformType==TRANSFORM_World &&
            NormalWorld->Input.Expression==LayerCall && Normal->B.Expression==Tangent->B.Expression &&
            Cast<UMaterialExpressionTwoSidedSign>(Normal->B.Expression) &&
            HasInput(Tangent,Sample) && HasInput(Slab->Anisotropy.Expression,Sample) &&
            Weight->Weight.Expression==OpticsCall && !HasInput(OpticsCall,Sample) &&
            !Knit->SRGB && !Knit->bFlipGreenChannel && Knit->CompressionNone &&
            Knit->AddressX==TA_Wrap && Knit->AddressY==TA_Wrap && Knit->MipGenSettings==TMGS_SimpleAverage &&
            Knit->Source.GetMipData(Raw,0) && Raw.Num()==P.KnitAxis->BGRA.Num() &&
            FMemory::Memcmp(Raw.GetData(),P.KnitAxis->BGRA.GetData(),Raw.Num())==0;
        if (!Test.TestTrue(TEXT("Actual Slab World Tangent + Anisotropy; shared UV, same normal, two-sided sign, optics disconnected from knit"),Graph))
            return false;
    }
    else if (!Test.TestTrue(TEXT("Legacy layered path, no knit sampler, unchanged tangent-normal mode"),
        !Sample && Master->bTangentSpaceNormal)) return false;
    TArray<const TCHAR*> Roles{TEXT("TF_BaseColor"),TEXT("TF_Normal"),TEXT("TF_ORM"),TEXT("TF_OpticsV1"),
        TEXT("MF_OpticsV1"),TEXT("M_Stocking"),TEXT("MI_Stocking"),TEXT("TF_MicroNormal"),TEXT("MF_LayeredNormals")};
    if (P.KnitAxis) Roles.Add(TEXT("TF_KnitAxis"));
    for (const TCHAR* Role:Roles)
    {
        auto* O=Asset(Role);
        if (!O || !O->HasAllFlags(RF_Public|RF_Standalone) ||
            FString(O->GetOutermost()->GetMetaData().GetValue(O,TEXT("ReachinStockings.MaterialOwner.V1")))!=Package ||
            (Save && !SaveAsset(O))) return false;
    }
    return !Save || SaveAsset(Mesh);
}

// Test actual StaticMesh vertex-instance tangent/sign and UV, not a canvas quad
// with a synthetic mirror coordinate. Native winding follows UE's clockwise face.
UStaticMesh* CouponMesh(UMaterialInterface* Material,FVector2f Center,bool MirrorU,bool MirrorV)
{
    FMeshDescription Desc;FStaticMeshAttributes Attr(Desc);Attr.Register();
    auto Positions=Attr.GetVertexPositions();auto Normals=Attr.GetVertexInstanceNormals();
    auto Tangents=Attr.GetVertexInstanceTangents();auto Signs=Attr.GetVertexInstanceBinormalSigns();
    auto UV=Attr.GetVertexInstanceUVs();UV.SetNumChannels(1);
    const FPolygonGroupID Group=Desc.CreatePolygonGroup();
    Attr.GetPolygonGroupMaterialSlotNames()[Group]=StockingMaterialSlot;
    const FVector3f Corners[]{{-50,-50,0},{50,-50,0},{50,50,0},{-50,50,0}};
    FVertexID V[4];
    for (int32 I=0;I<4;++I){V[I]=Desc.CreateVertex();Positions[V[I]]=Corners[I];}
    const int32 Indices[]{0,2,1,0,3,2};
    for (int32 I=0;I<6;I+=3)
    {
        FVertexInstanceID C[3];
        for (int32 J=0;J<3;++J)
        {
            const int32 K=Indices[I+J];C[J]=Desc.CreateVertexInstance(V[K]);
            Normals[C[J]]=FVector3f(0,0,1);
            Tangents[C[J]]=FVector3f(MirrorU?-1:1,0,0);
            Signs[C[J]]=MirrorU==MirrorV?1.f:-1.f;
            UV.Set(C[J],0,Center+FVector2f(Corners[K].X*(MirrorU?-1:1)*.0005f,
                Corners[K].Y*(MirrorV?-1:1)*.0005f));
        }
        Desc.CreateTriangle(Group,MakeArrayView(C));
    }
    auto* Mesh=NewObject<UStaticMesh>(GetTransientPackage(),NAME_None,RF_Transient);
    Mesh->GetStaticMaterials().Add(FStaticMaterial(Material,StockingMaterialSlot));
    return BuildRenderMesh(*Mesh,Desc,false)?Mesh:nullptr;
}

FNativeImage Fixture()
{
    FNativeImage I;I.Width=I.Height=64;I.BGRA.Init(0,64*64*4);
    auto Put=[&](int32 X,int32 Y,uint8 R,uint8 G,uint8 B)
    { const int32 J=4*(64*Y+X);I.BGRA[J]=B;I.BGRA[J+1]=G;I.BGRA[J+2]=R;I.BGRA[J+3]=255; };
    for (int32 Y=0;Y<64;++Y) for (int32 X=0;X<64;++X)
    {
        if (Y<23) Put(X,Y,128,X<32?255:1,255);   // +45°, -45°
        else if (Y<43) Put(X,Y,X<32?255:1,128,255); // cancellation across X=32
        else Put(X,Y,128,128,255);                 // incoherent covered region
    }
    for (int32 Y=44;Y<54;++Y) for (int32 X=3;X<25;++X) Put(X,Y,128,255,0); // coverage guard
    for (int32 Y=48;Y<60;++Y) for (int32 X=43;X<59;++X) Put(X,Y,1,X<51?132:124,255); // axial seam
    return I;
}

FVector3f RawPattern(int32 X,int32 Y)
{
    X=(X%64+64)%64;Y=(Y%64+64)%64;
    return FVector3f(float(64+(7*X+3*Y)%129),float(64+(11*X+19*Y)%129),float(220+(5*X+17*Y)%35))/255.f;
}
FVector3f ExpectedSample(double U,double V)
{
    const double X=U*64-.5,Y=V*64-.5;
    const int32 I=FMath::FloorToInt(X),J=FMath::FloorToInt(Y);
    return FMath::Lerp(FMath::Lerp(RawPattern(I,J),RawPattern(I+1,J),float(X-I)),
        FMath::Lerp(RawPattern(I,J+1),RawPattern(I+1,J+1),float(X-I)),float(Y-J));
}
bool VerifyRawSampling(FAutomationTestBase& Test)
{
    UWorld* W=GEditor?GEditor->GetEditorWorldContext().World():nullptr;
    if (!W) return false;
    FNativeImage Data;Data.Width=Data.Height=64;Data.BGRA.SetNumUninitialized(64*64*4);
    for (int32 Y=0;Y<64;++Y) for (int32 X=0;X<64;++X)
    {
        const FVector3f C=RawPattern(X,Y)*255;const int32 I=4*(64*Y+X);
        Data.BGRA[I]=uint8(FMath::RoundToInt(C.Z));Data.BGRA[I+1]=uint8(FMath::RoundToInt(C.Y));
        Data.BGRA[I+2]=uint8(FMath::RoundToInt(C.X));Data.BGRA[I+3]=255;
    }
    const FVector2f Tile(3,2.75f);
    TStrongObjectPtr<UMaterial> Mat(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Texture(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FString Error;
    // The earlier #98A probe uses exactly the production periodic sampler.
    if (!BuildMicroSamplingProbeForTest(Mat.Get(),Texture.Get(),Data,Tile,Error)) {Test.AddError(Error);return false;}
    TStrongObjectPtr<UMaterialInstanceDynamic> MID(UMaterialInstanceDynamic::Create(Mat.Get(),GetTransientPackage()));
    TStrongObjectPtr<UTextureRenderTarget2D> Target(NewObject<UTextureRenderTarget2D>(GetTransientPackage(),NAME_None,RF_Transient));
    Target->InitCustomFormat(16,16,PF_A32B32G32R32F,true);Target->UpdateResourceImmediate(true);
    const FVector2f UVs[]{{.137f,.183f},{-.137f,.183f},{.137f,-.183f},{.137f,.817f},{0,.183f},{1,.183f},{.137f,1},{.137f,1-1/Tile.Y}};
    TArray<FVector3f> Actuals;bool OK=true;
    for (const FVector2f UV:UVs)
    {
        MID->SetVectorParameterValue(TEXT("ProbeUV"),FLinearColor(UV.X,UV.Y,0,1));
        UKismetRenderingLibrary::ClearRenderTarget2D(W,Target.Get(),FLinearColor::Black);
        UKismetRenderingLibrary::DrawMaterialToRenderTarget(W,Target.Get(),MID.Get());FlushRenderingCommands();
        TArray<FLinearColor> Pixels;FReadSurfaceDataFlags Flags(RCM_MinMax);Flags.SetLinearToGamma(false);
        if (!Target->GameThread_GetRenderTargetResource()->ReadLinearColorPixels(Pixels,Flags)||Pixels.Num()!=256) return false;
        const FVector3f C(Pixels[136].R,Pixels[136].G,Pixels[136].B);Actuals.Add(C);
        const float E=FVector3f::Distance(C,ExpectedSample(double(UV.X)*Tile.X,1-(1-double(UV.Y))*Tile.Y));
        Test.AddInfo(FString::Printf(TEXT("REACHIN_UE98B_SAMPLE %.7g,%.7g error %.8g"),UV.X,UV.Y,E));
        OK&=Test.TestTrue(TEXT("Actual asymmetric tile sample"),FMath::IsFinite(E)&&E<.015f);
    }
    return OK&&Test.TestTrue(TEXT("Wrong phase, mirror and seam discriminators"),
        FVector3f::Distance(Actuals[0],ExpectedSample(UVs[0].X*Tile.X,UVs[0].Y*Tile.Y))>.1f&&
        FVector3f::Distance(Actuals[0],Actuals[1])>.1f&&FVector3f::Distance(Actuals[4],Actuals[5])<.015f&&
        FVector3f::Distance(Actuals[6],Actuals[7])<.015f);
}

bool VerifyWorld(FAutomationTestBase& Test)
{
    UWorld* W=GEditor?GEditor->GetEditorWorldContext().World():nullptr;
    if (!W) return false;
    const FVector2f Tile(3,2.75f);
    TStrongObjectPtr<UMaterial> Mat(NewObject<UMaterial>(GetTransientPackage(),NAME_None,RF_Transient));
    TStrongObjectPtr<UTexture2D> Tex(NewObject<UTexture2D>(GetTransientPackage(),NAME_None,RF_Transient));
    FString Error;
    if (!BuildKnitWorldProbeForTest(Mat.Get(),Tex.Get(),Fixture(),Tile,Error)) {Test.AddError(Error);return false;}
    TStrongObjectPtr<UMaterialInstanceDynamic> MID(UMaterialInstanceDynamic::Create(Mat.Get(),GetTransientPackage()));
    MID->SetVectorParameterValue(TEXT("ProbeNormal"),FLinearColor(.16f,-.11f,.98f,1));
    MID->SetScalarParameterValue(TEXT("ProbeAnisotropy"),.8f);
    FActorSpawnParameters Spawn;Spawn.ObjectFlags=RF_Transient;
    auto* A=W->SpawnActor<AStaticMeshActor>(FVector::ZeroVector,FRotator::ZeroRotator,Spawn);
    auto* Cam=W->SpawnActor<ASceneCapture2D>(FVector(0,0,170),FRotator(-90,0,0),Spawn);
    if (!A || !Cam){if(A)A->Destroy();if(Cam)Cam->Destroy();return false;}
    auto* C=Cam->GetCaptureComponent2D();
    auto* SM=A->GetStaticMeshComponent();SM->SetMobility(EComponentMobility::Movable);
    C->PrimitiveRenderMode=ESceneCapturePrimitiveRenderMode::PRM_UseShowOnlyList;
    C->ShowOnlyComponent(SM);C->CaptureSource=SCS_SceneColorHDRNoAlpha;
    C->ProjectionType=ECameraProjectionMode::Orthographic;C->OrthoWidth=80;
    C->bCaptureEveryFrame=false;C->bCaptureOnMovement=false;C->bAlwaysPersistRenderingState=false;
    C->ShowFlags.SetLighting(false);C->ShowFlags.SetTemporalAA(false);C->ShowFlags.SetAntiAliasing(false);
    C->PostProcessBlendWeight=1;
    auto& PP=C->PostProcessSettings;
    PP.bOverride_AutoExposureMethod=true;PP.AutoExposureMethod=EAutoExposureMethod::AEM_Manual;
    PP.bOverride_AutoExposureBias=true;PP.AutoExposureBias=0;
    PP.bOverride_AutoExposureApplyPhysicalCameraExposure=true;PP.AutoExposureApplyPhysicalCameraExposure=false;
    auto* RT=NewObject<UTextureRenderTarget2D>(Cam);RT->ClearColor=FLinearColor::Black;
    constexpr int32 Size=65;RT->InitCustomFormat(Size,Size,PF_FloatRGBA,true);RT->UpdateResourceImmediate(true);C->TextureTarget=RT;
    auto Read=[&](float View,FVector3f& Out)
    {
        MID->SetScalarParameterValue(TEXT("ProbeView"),View);
        C->CaptureScene();FlushRenderingCommands();C->CaptureScene();FlushRenderingCommands();
        TArray<FLinearColor> Pixels;FReadSurfaceDataFlags Flags(RCM_MinMax);Flags.SetLinearToGamma(false);
        if (!RT->GameThread_GetRenderTargetResource()->ReadLinearColorPixels(Pixels,Flags)||Pixels.Num()!=Size*Size) return false;
        const FLinearColor Pixel=Pixels[Size*(Size/2)+Size/2];Out=FVector3f(Pixel.R,Pixel.G,Pixel.B);return !Out.ContainsNaN();
    };
    struct FCase{const TCHAR* Name;FVector2f TiledUV;bool U,V;FVector Scale;FRotator Rotation;float AxisDegrees,Amount;bool Back=false;};
    const FCase Cases[]{
        {TEXT("signed-front"),{.22f,.20f},false,false,{1,1,1},FRotator::ZeroRotator,45,.8f},
        {TEXT("mirror-U"),{.22f,.20f},true,false,{1,1,1},FRotator::ZeroRotator,45,.8f},
        {TEXT("mirror-V-nonuniform"),{.22f,.20f},false,true,{1.40,.78,1.20},{19,31,-16},45,.8f},
        {TEXT("negative-axis-nonuniform"),{.77f,.20f},false,false,{1.40,.78,1.20},{19,31,-16},-45,.8f},
        {TEXT("back-face"),{.22f,.20f},false,false,{1,1,1},FRotator::ZeroRotator,45,.8f,true},
        {TEXT("opposite-moments-cancel"),{.5f,32.5f/64},false,false,{1,1,1},FRotator::ZeroRotator,0,0},
        {TEXT("zero-coverage"),{.2f,.76f},false,false,{1,1,1},FRotator::ZeroRotator,0,0},
        {TEXT("zero-coherence"),{.5f,.83f},false,false,{1,1,1},FRotator::ZeroRotator,0,0},
        {TEXT("axial-seam-filter-before-half-angle"),{51.f/64,54.5f/64},false,false,{1,1,1},FRotator::ZeroRotator,90,.8f}};
    bool OK=true;
    for (const auto& Q:Cases)
    {
        const FVector2f Center(Q.TiledUV.X/Tile.X,1-(1-Q.TiledUV.Y)/Tile.Y);
        TStrongObjectPtr<UStaticMesh> Mesh(CouponMesh(MID.Get(),Center,Q.U,Q.V));
        if (!Mesh){OK=false;break;}
        SM->SetStaticMesh(Mesh.Get());SM->SetMaterial(0,MID.Get());
        A->SetActorTransform(FTransform(Q.Rotation,FVector::ZeroVector,Q.Scale));
        const FVector T=Q.Rotation.RotateVector(FVector(Q.U?-1:1,0,0)), B=Q.Rotation.RotateVector(FVector(0,Q.V?-1:1,0));
        const FVector N=Q.Rotation.RotateVector(FVector::UpVector);
        const FVector Shaded=(T*.16+B*(-.11)+N*.98).GetSafeNormal();
        const FVector View=N*(Q.Back?-170:170);
        Cam->SetActorLocationAndRotation(View,(-View).Rotation());
        FVector3f Axis,Strength,Normal;
        if (!Read(0,Axis)||!Read(1,Strength)||!Read(2,Normal)){OK=false;break;}
        Axis=Axis*2-FVector3f(1,1,1);Normal=Normal*2-FVector3f(1,1,1);
        const double Theta=FMath::DegreesToRadians(double(Q.AxisDegrees));
        const FVector Raw=T*FMath::Cos(Theta)-B*FMath::Sin(Theta);
        const FVector Wanted=(Raw-Shaded*FVector::DotProduct(Raw,Shaded)).GetSafeNormal();
        const float AxisError=Q.Amount>0?float(1-FMath::Abs(FVector::DotProduct(FVector(Axis.GetSafeNormal()),Wanted))):0;
        const float NormalError=float(FVector::Distance(FVector(Normal),Shaded*(Q.Back?-1:1)));
        const float AmountError=FMath::Abs(Strength.X-Q.Amount);
        Test.AddInfo(FString::Printf(TEXT("REACHIN_UE98B_WORLD %s axis %.8g strength %.8g normal %.8g"),Q.Name,AxisError,AmountError,NormalError));
        OK&=Test.TestTrue(Q.Name,FMath::IsFinite(AxisError)&&AxisError<.015f&&AmountError<.025f&&NormalError<.035f&&
            FMath::Abs(Axis.Size()-1)<.035f && FMath::Abs(Strength.X-Strength.Y)<.015f && FMath::Abs(Strength.X-Strength.Z)<.015f);
        SM->SetStaticMesh(nullptr);
    }
    A->Destroy();Cam->Destroy();return OK;
}
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinKnitPayload,"ReachinStockings.KnitDirection.Payload",EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinKnitPayload::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Old,Micro,Knit;
    if (!Capture(*this,Recipe,Old,false,false)||!Capture(*this,Recipe,Micro,true,false)||!Capture(*this,Recipe,Knit,false,true)) return false;
    const auto& A=*Old.Material;const auto& B=*Micro.Material;const auto& K=*Knit.Material;
    const bool HaveAxis=Substrate::IsSubstrateEnabled()&&!FParse::Param(FCommandLine::Get(),TEXT("ReachinKnitExpectMissing"));
    bool OK=TestTrue(TEXT("Opt-in actual kind7 only where supported"),!A.KnitAxis&&!B.KnitAxis&&B.MicroNormal&&K.MicroNormal&&K.KnitAxis.IsSet()==HaveAxis);
    OK&=TestTrue(TEXT("Other native inputs and geometry unchanged"),SameImage(B.MicroNormal,K.MicroNormal)&&B.MicroTileScale==K.MicroTileScale&&
        SameImage(B.BaseColor,K.BaseColor)&&SameImage(B.ORM,K.ORM)&&SameImage(B.Normal,K.Normal)&&SameImage(B.Optics,K.Optics)&&
        FMemory::Memcmp(&B.Surface,&K.Surface,sizeof(B.Surface))==0&&Micro.Indices==Knit.Indices&&Micro.Vertices.Num()==Knit.Vertices.Num()&&
        FMemory::Memcmp(Micro.Vertices.GetData(),Knit.Vertices.GetData(),Knit.Vertices.Num()*sizeof(ReachinVertex))==0);
    OK&=TestTrue(TEXT("Knit changes bundle identity only if captured"),(FNativeMaterialAssets::BundleRootForTest(Package,B)!=FNativeMaterialAssets::BundleRootForTest(Package,K))==HaveAxis);
    if (HaveAxis && K.KnitAxis)
    {
        int32 Directional=0;bool OpaqueAlpha=true;
        for (int32 I=0;I<K.KnitAxis->BGRA.Num();I+=4)
        {
            const auto& D=K.KnitAxis->BGRA;
            if (D[I]>0 && (D[I+1]!=128 || D[I+2]!=128)) ++Directional;
            OpaqueAlpha&=D[I+3]==255;
        }
        OK&=TestTrue(TEXT("Actual valid linear knit texels"),!K.KnitAxis->bSRGB &&
            K.KnitAxis->Width==K.MicroNormal->Width && Directional>0 && OpaqueAlpha);
        FString RecipeFishnet=Recipe;
        if (RecipeFishnet.ReplaceInline(TEXT("plain_sheer_nylon"),TEXT("fishnet"))<1) return false;
        FCoreMesh Fishnet;FString FishnetError;
        OK&=TestTrue(TEXT("Actual unsupported fishnet returns no kind7 and retains micro"),
            GenerateCoreMesh(RecipeFishnet,{},{},false,Fishnet,FishnetError,true,true,true)&&
            Fishnet.Material&&Fishnet.Material->MicroNormal&&!Fishnet.Material->KnitAxis);
        if (!FishnetError.IsEmpty()) AddError(FishnetError);
    }

    ReachinAssetsInfo Info{};Info.micro_detail_resolution=Info.texture_resolution=64;
    TArray<uint8> RGBA;RGBA.Init(128,64*64*4);RGBA[0]=192;RGBA[1]=37;RGBA[2]=211;RGBA[3]=255;
    int32 Calls=0,AxisStatus=REACHIN_STATUS_OK;bool Malformed=false;
    auto Read=[&](uint32 Kind,ReachinImageView& V,FString&)->int32
    {
        if (Kind!=REACHIN_TEXTURE_MICRO_DETAIL_NORMAL&&Kind!=REACHIN_TEXTURE_MICRO_KNIT_AXIS) return REACHIN_STATUS_NOT_AVAILABLE;
        if (Kind==REACHIN_TEXTURE_MICRO_KNIT_AXIS){++Calls;if(AxisStatus!=REACHIN_STATUS_OK)return AxisStatus;}
        V.width=V.height=(Kind==REACHIN_TEXTURE_MICRO_KNIT_AXIS&&Malformed)?32:64;
        V.channels=4;V.color_space=REACHIN_COLORSPACE_LINEAR;V.data=RGBA.GetData();V.byte_len=RGBA.Num();return REACHIN_STATUS_OK;
    };
    FNativeMaterialPayload Probe;FString Error;
    OK&=TestTrue(TEXT("Opt-out does not request kind7"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,false)&&Calls==0&&!Probe.KnitAxis);
    if (Substrate::IsSubstrateEnabled())
    {
        OK&=TestTrue(TEXT("GL kind7 green unchanged"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&
            Probe.KnitAxis&&Probe.KnitAxis->BGRA[1]==37&&Probe.KnitAxis->BGRA[2]==192&&Probe.MicroNormal->BGRA[1]==218);
        Info.result_flags=REACHIN_RESULT_NORMAL_DX;
        OK&=TestTrue(TEXT("DX kind7 green same"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&
            Probe.KnitAxis&&Probe.KnitAxis->BGRA[1]==37&&Probe.MicroNormal->BGRA[1]==37);
        AxisStatus=REACHIN_STATUS_OUT_OF_RANGE;
        OK&=TestTrue(TEXT("Old DLL unknown kind7 -> micro only"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&!Probe.KnitAxis&&Probe.MicroNormal&&Probe.Warnings.Num()>0);
        AxisStatus=REACHIN_STATUS_NOT_AVAILABLE;
        OK&=TestTrue(TEXT("Missing map -> micro only"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&!Probe.KnitAxis&&Probe.MicroNormal);
        AxisStatus=REACHIN_STATUS_GENERATION_FAILED;
        OK&=TestTrue(TEXT("Hard kind7 error fails transactionally"),!CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&!Error.IsEmpty());
        AxisStatus=REACHIN_STATUS_OK;Malformed=true;
        OK&=TestTrue(TEXT("Malformed shape -> micro only"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&!Probe.KnitAxis&&Probe.MicroNormal);
        Malformed=false;Info.micro_detail_resolution=257;Calls=0;
        OK&=TestTrue(TEXT("NPOT 257 -> no kind7 request"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&!Probe.KnitAxis&&!Probe.MicroNormal&&Calls==0);
        Info.micro_detail_resolution=64;Calls=0;
        OK&=TestTrue(TEXT("No tangents -> no kind7 request"),CaptureNativeMaterial(Info,B.Surface,false,Read,Probe,Error,Recipe,true,true)&&!Probe.KnitAxis&&Calls==0);
    }
    else OK&=TestTrue(TEXT("Non-Substrate does not request kind7"),CaptureNativeMaterial(Info,B.Surface,true,Read,Probe,Error,Recipe,true,true)&&Calls==0&&!Probe.KnitAxis&&Probe.MicroNormal);
    if (OK) AddInfo(FString::Printf(TEXT("REACHIN_UE98B_PAYLOAD_PASS substrate=%d axis=%d"),int(Substrate::IsSubstrateEnabled()),int(K.KnitAxis.IsSet())));return OK;
}

IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinKnitWorld,"ReachinStockings.KnitDirection.WorldCoupon",EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinKnitWorld::RunTest(const FString&)
{
    if (!VerifyRawSampling(*this)||!VerifyWorld(*this)){AddError(TEXT("Native world knit coupon failed"));return false;}
    AddInfo(TEXT("REACHIN_UE98B_WORLD_PASS"));return true;
}
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinKnitGenerate,"ReachinStockings.KnitDirection.Generate",EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinKnitGenerate::RunTest(const FString&)
{
    FString Recipe,Error;FCoreMesh Core;
    if (!Capture(*this,Recipe,Core,true,true)) return false;
    const auto& P=*Core.Material;
    FGenerateInput In;In.Recipe=Recipe;In.DestinationPackage=Package;In.bGenerateNativeMaterial=true;In.bEnableMicroNormal=true;
    FNativeMaterialReceipt R;UStaticMesh* Mesh=nullptr;
    if (!GenerateAsset(In,Mesh,Error,&R)||!Mesh){AddError(Error);return false;}
    UMaterialInterface* Micro=Mesh->GetMaterial(0);const auto Hash=FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0));
    In.bEnableKnitDirection=true;
    if (!GenerateAsset(In,Mesh,Error,&R)||!Mesh){AddError(Error);return false;}
    UMaterialInterface* Knit=Mesh->GetMaterial(0);
    if (!TestTrue(TEXT("Independent knit bundle only on Substrate; same mesh"),(Knit!=Micro)==P.KnitAxis.IsSet()&&
        FStaticMeshOperations::ComputeSHAHash(*Mesh->GetMeshDescription(0))==Hash)) return false;
    In.bEnableKnitDirection=false;
    if (!GenerateAsset(In,Mesh,Error,&R)||!R.bReused||Mesh->GetMaterial(0)!=Micro) return false;
    In.bEnableKnitDirection=true;
    if (!GenerateAsset(In,Mesh,Error,&R)||!R.bReused||Mesh->GetMaterial(0)!=Knit||!CheckBundle(*this,Mesh,P,true)) return false;
    AddInfo(TEXT("REACHIN_UE98B_GENERATE_PASS"));return true;
}
IMPLEMENT_SIMPLE_AUTOMATION_TEST(FReachinKnitReopen,"ReachinStockings.KnitDirection.Reopen",EAutomationTestFlags::EditorContext|EAutomationTestFlags::EngineFilter)
bool FReachinKnitReopen::RunTest(const FString&)
{
    FString Recipe;FCoreMesh Core;
    if (!Capture(*this,Recipe,Core,true,true)||!CheckBundle(*this,LoadObject<UStaticMesh>(nullptr,MeshPath),*Core.Material,false)) return false;
    AddInfo(TEXT("REACHIN_UE98B_REOPEN_PASS"));return true;
}
}
#endif
