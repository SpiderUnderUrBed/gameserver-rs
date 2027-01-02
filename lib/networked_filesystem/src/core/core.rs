use std::any::Any;
use std::collections::HashMap;
use std::fmt::Display;
use std::fs;
use std::path::Path;
use std::process::Output;
use std::sync::Arc;
pub use networked_filesystem_core::*;
use serde::Deserialize;
use serde::Serialize;
use std::error::Error;

#[allow(dead_code)]
#[derive(Clone)]
pub struct FileOperations {
    state: HashMap<u64, LocalState>,
    //update: Notify,
}
impl FileOperations {
    pub fn new() -> FileOperations {
        FileOperations {
            state: HashMap::new(),
            //update: Notify::new(),
        }
    }

    pub fn from_known_request_bytes<S: FileRequestExecutable + 'static>(
        encoding: Vec<u8>,
    ) -> Result<Box<dyn FileRequestExecutable<Output = S::Output>>, FileRequestErrors> {
        let request = serde_json::from_slice::<Box<dyn FileRequest>>(&encoding)
            .map_err(|_| FileRequestErrors::CouldNotParse)?;

        match request.into_any().downcast::<S>() {
            Ok(request) => Ok(request as Box<dyn FileRequestExecutable<Output = S::Output>>),
            Err(_) => Err(FileRequestErrors::CouldNotFindRequest),
        }
    }
    pub fn from_tagged_request_bytes(
        encoding: Vec<u8>,
    ) -> Result<Box<dyn FileRequest>, FileRequestErrors> {
        serde_json::from_slice::<Box<dyn FileRequest>>(&encoding)
            .map_err(|_| FileRequestErrors::CouldNotParse)
    }
    pub fn from_tagged_request_value(
        encoding: serde_json::Value,
    ) -> Result<Box<dyn FileRequest>, FileRequestErrors> {
        serde_json::from_value::<Box<dyn FileRequest>>(encoding)
            .map_err(|_| FileRequestErrors::CouldNotParse)
    }
}
#[derive(Serialize, Deserialize, Debug)]
pub struct FsItem {
    pub name: String,
    pub is_dir: bool,
}
#[allow(dead_code)]
#[derive(Default)]
pub struct LocalCache {
    current_directory: Vec<FsItem>,
}

#[derive(Deserialize, Serialize)]
pub struct SrcAndDest {
    pub src: String,
    pub dest: String
}


#[derive(Clone, Debug)]
pub enum FileOperationResult {
    InvalidOperation,
    NoPath,
    Any(Arc<dyn Error + Send + Sync>)
}
impl Display for FileOperationResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileOperationResult::InvalidOperation => f.write_str("invalid operation"),
            FileOperationResult::NoPath => f.write_str("no path"),
            FileOperationResult::Any(error) => write!(f, "{}", error),
                    }
    }
}


impl Error for FileOperationResult {}

pub trait FileRequestExecutable: Send + Sync {
    type Output;
    fn execute(&self) -> Result<Self::Output, FileOperationResult>;
}
pub trait FileRequestDecoder: Sized {
    fn try_from_slice(id: Option<u8>, body: Vec<u8>) -> Result<Self, serde_json::Error>;
}

#[typetag::serde(tag = "type")]
pub trait FileRequest: Send + Sync {
    fn as_any(&self) -> &dyn Any;
    fn into_any(self: Box<Self>) -> Box<dyn Any>;
    fn execute_bytes(&self) -> Result<Vec<u8>, FileOperationResult>;
}
#[typetag::serde(tag = "type")]
pub trait FileResponse {
    // fn item_id() -> u8;
    fn as_any(&self) -> &dyn Any;
}

#[derive(Serialize, Deserialize, Debug)]
pub struct DirectoryResponse {
    pub id: u8,
    pub directory: Vec<FsItem>,
}
#[typetag::serde]
impl FileResponse for DirectoryResponse {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct CannonolizeResponse {
    pub id: u8,
    pub path: String,
}
#[typetag::serde]
impl FileResponse for CannonolizeResponse {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Serialize, Deserialize, Debug)]
pub struct SizeResponse {
    pub id: u8,
    pub size: u64,
}
#[typetag::serde]
impl FileResponse for SizeResponse {
    fn as_any(&self) -> &dyn Any {
        self
    }
}


#[derive(Deserialize, Serialize)]
pub struct CannonolizeRequest {
    pub id: u8,
    pub path: String,
}
#[typetag::serde]
impl FileRequest for CannonolizeRequest {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> { 
        self 
    }
    fn execute_bytes(&self) -> Result<Vec<u8>, FileOperationResult> {
        self.execute()
            .map(|o| serde_json::to_vec(&o).unwrap())
            .map_err(|e| e.clone())
    }
}
impl FileRequestDecoder for CannonolizeRequest {
    fn try_from_slice(id: Option<u8>, body: Vec<u8>) -> Result<Self, serde_json::Error> {
        let mut request = serde_json::from_slice::<Self>(&body)?;
        request.id = id.unwrap_or(0);
        Ok(request)
    }
}
impl FileRequestExecutable for CannonolizeRequest {
    type Output = CannonolizeResponse;
    fn execute(&self) -> Result<Self::Output, FileOperationResult>{
        let path_buf = fs::canonicalize(self.path.clone())
            .map_err(|_| FileOperationResult::InvalidOperation)?;
        if let Some(path) = path_buf.to_str(){
            let response = CannonolizeResponse {
                id: self.id,
                path: path.to_owned()
            };
            //serde_json::to_vec(&response).unwrap()
            Ok(response)
        } else {
            Err(FileOperationResult::InvalidOperation)
        }
    }
}
#[derive(Deserialize, Serialize)]
pub struct LsRequest {
    pub id: u8,
    pub location: String,
}

#[typetag::serde]
impl FileRequest for LsRequest {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> { 
        self 
    }
    fn execute_bytes(&self) -> Result<Vec<u8>, FileOperationResult> {
        self.execute()
            .map(|o| serde_json::to_vec(&o).unwrap())
            .map_err(|e| e.clone())
    }
}

impl FileRequestExecutable for LsRequest {
    type Output = DirectoryResponse;

    fn execute(&self) -> Result<DirectoryResponse, FileOperationResult> {
        let path = Path::new(&self.location);
        if path.is_dir() {
            let mut response = DirectoryResponse {
                id: self.id,
                directory: Vec::new(),
            };
            for entry in fs::read_dir(path).map_err(|_| FileOperationResult::InvalidOperation)? {
                let entry = entry.map_err(|_| FileOperationResult::InvalidOperation)?;
                let path = entry.path();
                response.directory.push(FsItem {
                    name: {
                        path.file_name().unwrap().to_string_lossy().to_string()
                    },
                    is_dir: path.is_dir(),
                })
            }
            Ok(response)
        } else {
            return Err(FileOperationResult::InvalidOperation);
        }
    }
}
impl FileRequestDecoder for LsRequest {
    fn try_from_slice(id: Option<u8>, body: Vec<u8>) -> Result<Self, serde_json::Error> {
        let mut request = serde_json::from_slice::<Self>(&body)?;
        request.id = id.unwrap_or(0);
        Ok(request)
    }
}

#[derive(Deserialize, Serialize)]
pub struct SizeRequest {
    pub id: u8,
    pub location: String
}
impl FileRequestDecoder for SizeRequest {
    fn try_from_slice(id: Option<u8>, body: Vec<u8>) -> Result<Self, serde_json::Error> {
        let mut request = serde_json::from_slice::<Self>(&body)?;
        request.id = id.unwrap_or(0);
        Ok(request)
    }
}

#[typetag::serde]
impl FileRequest for SizeRequest {
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn into_any(self: Box<Self>) -> Box<dyn Any> { 
        self 
    }
    fn execute_bytes(&self) -> Result<Vec<u8>, FileOperationResult> {
        self.execute()
            .map(|o| serde_json::to_vec(&o).unwrap())
            .map_err(|e| e.clone())
    }
}
impl FileRequestExecutable for SizeRequest {
    type Output = SizeResponse;

    fn execute(&self) -> Result<SizeResponse, FileOperationResult>{
        let metadata = fs::metadata(self.location.clone())
            .map_err(|_| FileOperationResult::InvalidOperation)?;

        let response = SizeResponse {
            id: self.id,
            size: metadata.len()
        };
        Ok(response)
    }
}

#[derive(Deserialize, Serialize)]
pub struct MvRequest {
    #[serde(flatten)]
    pub common: SrcAndDest
}
impl FileRequestExecutable for MvRequest {
    type Output = ();

    fn execute(&self) -> Result<(), FileOperationResult> {
        match std::fs::rename(self.common.src.clone(), self.common.dest.clone()){
            Ok(_) => Ok(()),
            Err(e) => Err(FileOperationResult::Any(Arc::from(e)))
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct CpRequest {
    #[serde(flatten)]
    pub common: SrcAndDest
}
impl FileRequestExecutable for CpRequest {
    type Output = ();

    fn execute(&self) -> Result<(), FileOperationResult> {
        match std::fs::copy(self.common.src.clone(), self.common.dest.clone()){
            Ok(_) => Ok(()),
            Err(e) => Err(FileOperationResult::Any(Arc::from(e)))
        }
    }
}


#[derive(Deserialize, Serialize)]
pub struct ZipRequest {
    #[serde(flatten)]
    pub common: SrcAndDest
}
impl FileRequestExecutable for ZipRequest {
    type Output = ();

    fn execute(&self) -> Result<(), FileOperationResult> {
        let dest_path = Path::new(&self.common.dest);
        let src_path = Path::new(&self.common.src);

        let final_dest = if dest_path.exists() && dest_path.is_dir() {
            if let Some(filename) = src_path.file_name() {
                dest_path.join(filename)
            } else {
                dest_path.to_path_buf()
            }
        } else {
            dest_path.to_path_buf()
        };

        let file = std::fs::File::create(&final_dest)
            .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;

        let mut zip = zip::ZipWriter::new(file);

        let options = zip::write::SimpleFileOptions::default();

        if src_path.is_dir() {
            let dir_name = src_path.file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| FileOperationResult::Any(Arc::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid directory name")
                )))?;

            fn zip_directory(zip: &mut zip::ZipWriter<std::fs::File>, path: &Path, prefix: &str, options: zip::write::SimpleFileOptions) -> std::io::Result<()> {
                for entry in std::fs::read_dir(path)? {
                    let entry = entry?;
                    let entry_path = entry.path();
                    let name = entry_path.file_name()
                        .and_then(|n| n.to_str())
                        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid filename"))?;
                    let zip_path = format!("{}/{}", prefix, name);

                    if entry_path.is_dir() {
                        zip.add_directory(&zip_path, options)?;
                        zip_directory(zip, &entry_path, &zip_path, options)?;
                    } else {
                        zip.start_file(&zip_path, options)?;
                        let mut f = std::fs::File::open(&entry_path)?;
                        std::io::copy(&mut f, zip)?;
                    }
                }
                Ok(())
            }
            zip.add_directory(dir_name, options)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
            zip_directory(&mut zip, &src_path, dir_name, options)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
        } else {
            let filename = src_path.file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| FileOperationResult::Any(Arc::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidInput, "Invalid filename")
                )))?;
            
            zip.start_file(filename, options)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;

            let mut src_file = std::fs::File::open(&src_path)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;

            std::io::copy(&mut src_file, &mut zip)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
        }
        
        zip.finish()
            .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;

        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
pub struct UnzipRequest {
    #[serde(flatten)]
    pub common: SrcAndDest
}
impl FileRequestExecutable for UnzipRequest {
    type Output = ();

    fn execute(&self) -> Result<(), FileOperationResult> {
        let dest_path = Path::new(&self.common.dest);
        let src_path = Path::new(&self.common.src);

        if !src_path.exists(){
            return Err(FileOperationResult::Any(Arc::new(
                std::io::Error::new(std::io::ErrorKind::InvalidInput, "Source zip file not found")
            )));
        } 

        let file = std::fs::File::open(&src_path)
             .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
        
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;

        if !(dest_path.exists() && dest_path.is_dir()){
            std::fs::create_dir_all(&dest_path)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
        }

        for i in 0..archive.len(){
            let mut file = archive.by_index(i)
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
            let filename = file.name()
                .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;


            let out_path = dest_path.join(Path::new(&filename.to_string()));

            if file.is_dir() {
                std::fs::create_dir_all(&out_path)
                    .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
            } else {
                if let Some(p) = out_path.parent() {
                    if !p.exists() {
                        std::fs::create_dir_all(p)
                            .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
                    }
                }
                let mut outfile = std::fs::File::create(&out_path)
                    .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
                
                std::io::copy(&mut file, &mut outfile)
                    .map_err(|e| FileOperationResult::Any(Arc::new(e)))?;
            }
        }

        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
pub enum FileRequestErrors {
    NoRequestHeader,
    CouldNotFindRequest,
    InvalidRequestHeader,
    InvalidBody,
    CouldNotParse,
}
